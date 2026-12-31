use std::time::SystemTime;

use base64ct::{Base64, Encoding};
use jiff::Timestamp;
use serde_json::{Value, json};
use sync_client::Method;

use crate::{
    Answer, Asked,
    state::{Caller, PublicTemplate, State, Template, Vault},
};

const FIELDS: [&str; 6] = [
    "audience",
    "group_id",
    "name",
    "description",
    "include_samples",
    "encrypted",
];

impl Template {
    fn read(&mut self, body: &Value, now: SystemTime) {
        for field in FIELDS {
            if let Some(value) = body.get(field) {
                self.fields[field] = value.clone();
            }
        }
        if let Some(payload) = body.get("payload") {
            self.payload = payload.clone();
            self.version += 1;
        }
        self.updated_at = now;
    }
}

impl State {
    pub fn replace_template(&mut self, id: &str, content: &[u8]) {
        let vaults = self.vaults.values_mut();
        let templates = vaults.flat_map(|vault| &mut vault.templates);
        for template in templates.filter(|template| template.id == id) {
            template.payload = json!(Base64::encode_string(content));
            template.fields["encrypted"] = json!(false);
        }
    }

    /// Puts a template in the marketplace, or behind a link when it is not `listed`.
    pub fn publish_template(&mut self, slug: &str, fields: &Value, content: &[u8], listed: bool) {
        let mut fields = fields.clone();
        fields["slug"] = json!(slug);
        self.public_templates
            .retain(|template| template.fields["slug"] != slug);
        self.public_templates.push(PublicTemplate {
            fields,
            payload: Base64::encode_string(content),
            is_listed: listed,
        });
    }

    /// The templates that anyone can get now, with those that members published.
    fn open_templates(&self) -> impl Iterator<Item = PublicTemplate> {
        let vaults = self
            .vaults
            .values()
            .filter(|vault| vault.allows_public_links);
        let published = vaults.flat_map(|vault| {
            let templates = vault.templates.iter();
            let templates = templates.filter(|template| template.fields["audience"] != "team");
            templates.map(|template| PublicTemplate {
                fields: vault.describe_template(template),
                payload: template.payload.as_str().unwrap_or_default().to_owned(),
                is_listed: template.fields["audience"] == "market",
            })
        });
        self.public_templates.iter().cloned().chain(published)
    }

    pub fn market(&self, asked: &Asked) -> Answer {
        let query = asked.query("q").unwrap_or_default().to_lowercase();
        let found = self.open_templates().filter(|template| {
            let name = template.fields["name"].as_str().unwrap_or_default();
            let kind = asked.query("kind");
            template.is_listed
                && kind.is_none_or(|kind| template.fields["kind"] == kind)
                && name.to_lowercase().contains(&query)
        });
        let found: Vec<_> = found.map(|template| template.fields).collect();
        Answer::json(&json!(found))
    }

    pub fn public_template(&self, slug: &str) -> Answer {
        let mut templates = self.open_templates();
        match templates.find(|template| template.fields["slug"] == slug) {
            Some(PublicTemplate {
                fields, payload, ..
            }) => Answer::json(&json!({ "template": fields, "payload": payload })),
            None => Answer::error(404, "not_found"),
        }
    }
}

impl Vault {
    pub fn template_route(
        &mut self,
        asked: &Asked,
        rest: &[&str],
        caller: &Caller,
        number: u64,
        now: SystemTime,
    ) -> Answer {
        let role = self.role(&caller.email);
        let is_manager = matches!(role, "owner" | "admin");
        let can_share = is_manager || role == "editor";
        let body = asked.body();
        let is_public = body["audience"]
            .as_str()
            .is_some_and(|audience| audience != "team");
        if is_public && !self.allows_public_links {
            return Answer::error(403, "public_links_disabled");
        }
        if !body["audience"].is_null() && body["encrypted"] == is_public {
            return Answer::error(400, "invalid_input");
        }
        match (asked.method, rest) {
            (Method::Get, [""]) => {
                let templates = self.templates.iter();
                let templates = templates
                    .filter(|template| is_manager || self.is_for(template, &caller.user_id));
                let templates = templates.map(|template| self.describe_template(template));
                return Answer::json(&json!({ "templates": templates.collect::<Vec<_>>() }));
            }
            (Method::Post, [""]) if !can_share => {
                return Answer::error(403, "insufficient_role");
            }
            (Method::Post, [""]) => {
                let mut template = Template {
                    id: format!("template-{number}"),
                    owner: caller.user_id.clone(),
                    fields: json!({ "kind": body["kind"] }),
                    payload: Value::Null,
                    version: 0,
                    updated_at: now,
                };
                template.read(&body, now);
                let answer = Answer::json(&self.describe_template(&template));
                self.templates.push(template);
                return answer;
            }
            _ => {}
        }
        let [id, rest @ ..] = rest else {
            return Answer::error(404, "not_found");
        };
        let found = self.templates.iter().position(|template| {
            template.id == *id && (is_manager || self.is_for(template, &caller.user_id))
        });
        let Some(index) = found else {
            return Answer::error(404, "not_found");
        };
        let template = &mut self.templates[index];
        let is_for_team = template.fields["audience"] == "team";
        if (asked.method, rest) == (Method::Put, &["payload"][..])
            && body["encrypted"] != is_for_team
        {
            return Answer::error(400, "invalid_input");
        }
        let is_own = template.owner == caller.user_id;
        match (asked.method, rest) {
            (Method::Get, ["payload"]) => Answer::json(&json!({
                "payload": template.payload,
                "encrypted": template.fields["encrypted"],
                "version": template.version,
            })),
            (Method::Delete, []) if is_manager || is_own => {
                self.templates.remove(index);
                Answer::done()
            }
            (Method::Patch, []) | (Method::Put, ["payload"])
                if is_manager || is_own && can_share =>
            {
                template.read(&body, now);
                Answer::json(&self.describe_template(&self.templates[index]))
            }
            (Method::Delete | Method::Patch, []) | (Method::Put, ["payload"]) => {
                Answer::error(403, "insufficient_role")
            }
            _ => Answer::error(404, "not_found"),
        }
    }

    fn role(&self, email: &str) -> &str {
        self.members
            .get(email)
            .map_or("", |member| member.role.as_str())
    }

    fn is_for(&self, template: &Template, user: &str) -> bool {
        if template.fields["audience"] != "team" {
            return template.owner == user;
        }
        let Some(group) = template.fields["group_id"].as_str() else {
            return true;
        };
        let mut groups = self.groups.iter().filter(|known| known.id == group);
        template.owner == user
            || groups.any(|group| group.members.iter().any(|member| member == user))
    }

    fn describe_template(&self, template: &Template) -> Value {
        let mut described = template.fields.clone();
        let group = self
            .groups
            .iter()
            .find(|group| Some(group.id.as_str()) == template.fields["group_id"].as_str());
        described["group_name"] = json!(group.map(|group| &group.name));
        described["id"] = json!(template.id);
        described["owner_id"] = json!(template.owner);
        described["owner_name"] = json!("Owner");
        described["version"] = json!(template.version);
        described["slug"] = json!(format!("slug-{}", template.id));
        described["status"] = json!("published");
        let time = Timestamp::try_from(template.updated_at).ok();
        described["updated_at"] = json!(time.map(|at| at.to_string()));
        described
    }
}
