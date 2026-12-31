use serde_json::{Value, json};
use sync::{Access, AccessLevel, AccessRule, PathRule, Principal, UserId, VaultId};
use sync_client::Method;

use crate::{
    Answer, Asked,
    state::{Caller, Group, Invite, State, Vault},
    vaults::access_for,
};

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

fn texts(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().map(text).collect()
}

impl Group {
    fn describe(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "member_ids": self.members })
    }
}

impl Invite {
    fn describe(&self) -> Value {
        json!({
            "id": self.id,
            "vault_id": self.vault,
            "invitee_email": self.email,
            "role": self.role,
            "accepted": self.is_accepted,
        })
    }
}

impl Vault {
    /// The parts of the overview that only managers get.
    pub fn describe_rules(&self) -> Vec<Value> {
        self.rules.iter().map(|rule| json!(rule)).collect()
    }

    pub fn describe_groups(&self) -> Vec<Value> {
        self.groups.iter().map(Group::describe).collect()
    }

    /// Lets the rules follow a renamed file. The rule of a folder is copied with its first file,
    /// unless the other folder has a rule or a file already.
    pub fn carry_rules(&mut self, old: &str, new: &str) {
        let mut carried = Vec::new();
        for rule in &mut self.rules {
            if rule.path == old {
                new.clone_into(&mut rule.path);
                continue;
            }
            let rest = rule
                .path
                .ends_with('/')
                .then(|| old.strip_prefix(&rule.path));
            let Some(target) = rest.flatten().and_then(|rest| new.strip_suffix(rest)) else {
                continue;
            };
            if target.ends_with('/')
                && !target.starts_with(&rule.path)
                && !rule.path.starts_with(target)
            {
                carried.push(PathRule {
                    path: target.to_owned(),
                    ..rule.clone()
                });
            }
        }
        for rule in carried {
            let has_rule = self.rules.iter().any(|known| known.path == rule.path);
            let mut files = self.files.iter();
            let has_file = files
                .any(|(path, file)| !file.deleted && path != new && path.starts_with(&rule.path));
            if !has_rule && !has_file {
                self.rules.push(rule);
            }
        }
    }

    /// Works out the access of one member, like the server does. Rules nearer to a file win.
    fn access_of(&self, user: &str, role: &str) -> Access {
        let Access::Limited { base, .. } = access_for(role) else {
            return Access::Full;
        };
        let is_in = |principal: &Principal| match principal {
            Principal::User(id) => id.as_str() == user,
            Principal::Group(id) => {
                let mut groups = self.groups.iter().filter(|group| group.id == *id);
                groups.any(|group| group.members.iter().any(|member| member == user))
            }
        };
        let mut rules: Vec<_> = self.rules.iter().collect();
        rules.sort_by_key(|rule| rule.path.len());
        let mut compiled: Vec<AccessRule> = Vec::new();
        for rule in rules {
            let entries = rule.entries.iter().filter(|entry| is_in(&entry.principal));
            let own = entries.map(|entry| entry.level).max();
            let covering = compiled
                .iter()
                .rfind(|known| known.path.ends_with('/') && rule.path.starts_with(&known.path));
            let inherited = covering.map_or(base, |known| known.level);
            let own = own.unwrap_or(AccessLevel::None);
            compiled.push(AccessRule {
                path: rule.path.clone(),
                level: if rule.restricted {
                    own
                } else {
                    own.max(inherited)
                },
            });
        }
        Access::Limited {
            base,
            rules: compiled,
        }
    }
}

impl State {
    pub fn pending_invites(&self, vault: &str) -> Vec<Value> {
        let invites = self.invites.iter();
        invites
            .filter(|invite| invite.vault == vault && !invite.is_accepted)
            .map(Invite::describe)
            .collect()
    }

    pub fn update_access(&mut self, id: &str) {
        let Some(vault) = self.vaults.get_mut(id) else {
            return;
        };
        let members: Vec<_> = vault
            .members
            .iter()
            .filter_map(|(email, member)| {
                let user = &self.accounts.get(email)?.user_id;
                Some((email.clone(), vault.access_of(user, &member.role)))
            })
            .collect();
        for (email, access) in members {
            if let Some(member) = vault.members.get_mut(&email) {
                member.access = access;
            }
        }
    }

    pub fn email_of(&self, user: &str) -> Option<String> {
        let mut accounts = self.accounts.iter();
        accounts
            .find(|(_, account)| account.user_id == user)
            .map(|(email, _)| email.clone())
    }

    /// Replaces the account keys of someone, as a password reset without recovery key does.
    pub fn replace_public_key(&mut self, email: &str, key: &str) {
        if let Some(account) = self.accounts.get_mut(email) {
            account.public_key = json!(key);
        }
        for vault in self.vaults.values_mut() {
            if let Some(member) = vault.members.get_mut(email) {
                member.sealed_key = None;
            }
        }
    }

    pub fn path_rules(&self, vault: &VaultId) -> Vec<PathRule> {
        let vault = self.vaults.get(vault.as_str());
        vault.map(|vault| vault.rules.clone()).unwrap_or_default()
    }

    /// What the managers of a vault do. The caller is known to be a member.
    pub fn sharing_route(
        &mut self,
        asked: &Asked,
        id: &str,
        rest: &[&str],
        caller: &Caller,
    ) -> Answer {
        let role = self
            .vaults
            .get(id)
            .and_then(|vault| vault.members.get(&caller.email))
            .map(|member| member.role.clone())
            .unwrap_or_default();
        let is_leaving = asked.method == Method::Delete
            && matches!(rest, ["members", user] if *user == caller.user_id);
        if !is_leaving && !matches!(role.as_str(), "owner" | "admin") {
            return Answer::error(403, "insufficient_role");
        }
        let body = asked.body();
        let answer = match (asked.method, rest) {
            (Method::Post, ["invites"]) => self.create_invite(id, &body),
            (Method::Delete, ["invites", invite]) => {
                self.invites.retain(|known| known.id != *invite);
                Answer::done()
            }
            (method, ["members", user]) => self.change_member(id, user, method, &body),
            (method, ["groups", rest @ ..]) => self.change_group(id, rest, method, &body),
            (Method::Get, ["access"]) => {
                let rules = self.vaults.get(id).map(|vault| &vault.rules);
                Answer::json(&json!(rules))
            }
            (Method::Put, ["access"]) => self.put_rule(id, body),
            (Method::Patch, [""]) => self.change_settings(id, &body),
            _ => Answer::error(404, "not_found"),
        };
        self.update_access(id);
        answer
    }

    fn create_invite(&mut self, id: &str, body: &Value) -> Answer {
        let email = text(&body["invitee_email"]).to_lowercase();
        let Some(vault) = self.vaults.get(id) else {
            return Answer::error(404, "not_found");
        };
        if vault.members.contains_key(&email) {
            return Answer::error(409, "already_exists");
        }
        let domain = email.split('@').nth(1).unwrap_or_default();
        let domains = &vault.allowed_domains;
        if !domains.is_empty() && !domains.iter().any(|known| known == domain) {
            return Answer::error(403, "domain_not_allowed");
        }
        if vault.managed_key.is_some() && !body["encrypted_vault_key"].is_null() {
            return Answer::error(400, "invalid_input");
        }
        let grants = body["grants"].as_array().cloned().unwrap_or_default();
        if (body["role"] == "guest") == grants.is_empty() {
            return Answer::error(400, "invalid_input");
        }
        let vault = VaultId::new(id);
        let key = text(&body["encrypted_vault_key"]);
        let (known, token) = self.invite(&vault, &email, &text(&body["role"]), &key);
        let Some(invite) = self.invites.iter_mut().find(|invite| invite.id == known) else {
            return Answer::error(500, "internal");
        };
        invite.id = text(&body["id"]);
        invite.grants = grants
            .iter()
            .map(|grant| (text(&grant["path"]), grant["can_write"] == true))
            .collect();
        let mut answer = invite.describe();
        answer["encrypted_vault_key"] = json!(key);
        answer["invite_token"] = json!(token);
        answer["invite_url"] = json!(format!("https://sync.invalid/invite/{token}"));
        Answer::json(&answer)
    }

    fn change_member(&mut self, id: &str, user: &str, method: Method, body: &Value) -> Answer {
        let email = self.email_of(user).unwrap_or_default();
        let Some(vault) = self.vaults.get_mut(id) else {
            return Answer::error(404, "not_found");
        };
        match vault.members.get_mut(&email) {
            None => Answer::error(404, "not_found"),
            Some(member) if member.role == "owner" => Answer::error(403, "insufficient_role"),
            Some(member) if method == Method::Patch => {
                member.role = text(&body["role"]);
                Answer::done()
            }
            Some(_) => {
                vault.members.shift_remove(&email);
                for group in &mut vault.groups {
                    group.members.retain(|member| member != user);
                }
                let gone = Principal::User(UserId::new(user));
                for rule in &mut vault.rules {
                    rule.set(&gone, None);
                }
                vault.rules.retain(|rule| !rule.is_none());
                Answer::done()
            }
        }
    }

    fn change_group(&mut self, id: &str, rest: &[&str], method: Method, body: &Value) -> Answer {
        let number = self.number();
        let Some(vault) = self.vaults.get_mut(id) else {
            return Answer::error(404, "not_found");
        };
        let name = body["name"].as_str().map(str::to_owned);
        let is_other = |group: &Group| rest.first() != Some(&group.id.as_str());
        if vault
            .groups
            .iter()
            .any(|group| is_other(group) && name.as_ref() == Some(&group.name))
        {
            return Answer::error(409, "group_name_taken");
        }
        match (method, rest) {
            (Method::Post, []) => {
                let group = Group {
                    id: format!("group-{number}"),
                    name: name.unwrap_or_default(),
                    members: texts(&body["member_ids"]),
                };
                let answer = Answer::json(&group.describe());
                vault.groups.push(group);
                answer
            }
            (Method::Patch, [group]) => {
                let Some(group) = vault.groups.iter_mut().find(|known| known.id == *group) else {
                    return Answer::error(404, "not_found");
                };
                if let Some(name) = name {
                    group.name = name;
                }
                if body["member_ids"].is_array() {
                    group.members = texts(&body["member_ids"]);
                }
                Answer::json(&group.describe())
            }
            (Method::Delete, [group]) => {
                vault.groups.retain(|known| known.id != *group);
                let templates = vault.templates.iter_mut();
                for template in templates.filter(|known| known.fields["group_id"] == *group) {
                    template.fields["group_id"] = Value::Null;
                }
                let gone = Principal::Group((*group).to_owned());
                for rule in &mut vault.rules {
                    rule.set(&gone, None);
                }
                vault.rules.retain(|rule| !rule.is_none());
                Answer::done()
            }
            _ => Answer::error(404, "not_found"),
        }
    }

    fn put_rule(&mut self, id: &str, body: Value) -> Answer {
        let (Some(vault), Ok(rule)) = (
            self.vaults.get_mut(id),
            serde_json::from_value::<PathRule>(body),
        ) else {
            return Answer::error(400, "invalid_input");
        };
        vault.rules.retain(|known| known.path != rule.path);
        if rule.is_none() {
            return Answer::done();
        }
        let answer = Answer::json(&json!(rule));
        vault.rules.push(rule);
        answer
    }

    fn change_settings(&mut self, id: &str, body: &Value) -> Answer {
        let Some(vault) = self.vaults.get_mut(id) else {
            return Answer::error(404, "not_found");
        };
        if body["allowed_email_domains"].is_array() {
            vault.allowed_domains = texts(&body["allowed_email_domains"]);
        }
        if let Some(allowed) = body["allow_guests"].as_bool() {
            vault.allows_guests = allowed;
        }
        if let Some(allowed) = body["allow_public_links"].as_bool() {
            vault.allows_public_links = allowed;
        }
        Answer::json(&vault.describe_settings(id))
    }
}
