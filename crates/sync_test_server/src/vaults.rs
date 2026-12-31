use base64ct::{Base64, Encoding};
use indexmap::IndexMap;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sync::{Access, AccessLevel, PathRule, Principal, RuleEntry, SyncPath, UserId, VaultId};
use sync_client::Method;

use crate::{
    Answer, Asked,
    shares::seconds,
    state::{Caller, File, Invite, Member, State, Vault},
};

impl Vault {
    fn new(name: &str, managed_key: Option<String>, team: Option<String>) -> Self {
        Self {
            name: name.to_owned(),
            members: IndexMap::new(),
            managed_key,
            team,
            files: IndexMap::new(),
            events: Vec::new(),
            oldest_cursor: 0,
            groups: Vec::new(),
            rules: Vec::new(),
            allowed_domains: Vec::new(),
            allows_guests: true,
            allows_public_links: true,
            shares: Vec::new(),
            templates: Vec::new(),
            agents: Vec::new(),
        }
    }

    pub fn describe_settings(&self, id: &str) -> Value {
        json!({
            "id": id,
            "name": self.name,
            "allowed_email_domains": self.allowed_domains,
            "allow_guests": self.allows_guests,
            "allow_public_links": self.allows_public_links,
            "encryption_mode": self.encryption_mode(),
            "team_id": self.team,
        })
    }

    fn summary(&self, member: &Member) -> Value {
        let files = self.files.iter().filter(|(path, _)| {
            let path = path.parse::<SyncPath>();
            path.is_ok_and(|path| member.access.can_read(&path))
        });
        let files: Vec<_> = files.collect();
        let live = || files.iter().filter(|(_, file)| !file.deleted);
        let notes = live().filter(|(path, _)| {
            path.to_lowercase().ends_with(".md") && !path.starts_with(".pitaya/")
        });
        let latest = |file: &File| file.versions.last().cloned();
        let bytes = live().filter_map(|(_, file)| Some(latest(file)?.body.len()));
        let changes = files.iter().filter_map(|(_, file)| Some(latest(file)?.at));
        json!({
            "note_count": notes.count(),
            "file_count": live().count(),
            "content_bytes": bytes.sum::<usize>(),
            "last_change_at": changes.max().map(seconds),
            "has_member_keys": self.members.values().any(|member| member.sealed_key.is_some()),
        })
    }

    pub fn has_key(&self, member: &Member) -> bool {
        self.managed_key.is_some() || member.sealed_key.is_some()
    }

    pub fn encryption_mode(&self) -> &'static str {
        match self.managed_key {
            Some(_) => "managed",
            None => "e2e",
        }
    }

    pub fn stored_bytes(&self) -> usize {
        let versions = self.files.values().flat_map(|file| &file.versions);
        versions.map(|version| version.body.len()).sum()
    }

    fn describe(&self, id: &str, member: &Member) -> Value {
        json!({
            "id": id,
            "name": self.name,
            "role": member.role,
            "encryption_mode": self.encryption_mode(),
            "storage_used_bytes": self.stored_bytes(),
            "has_key": self.has_key(member),
            "member_count": self.members.len(),
            "team_id": self.team,
        })
    }
}

/// The first letter and the domain of an address.
fn hint(email: &str) -> Option<String> {
    let (name, domain) = email.split_once('@')?;
    Some(format!("{}•••@{domain}", name.chars().next()?))
}

pub(crate) fn access_for(role: &str) -> Access {
    let base = match role {
        "owner" | "admin" => return Access::Full,
        "editor" => AccessLevel::Edit,
        "viewer" => AccessLevel::View,
        _ => AccessLevel::None,
    };
    Access::Limited {
        base,
        rules: Vec::new(),
    }
}

fn describe_access(access: &Access) -> Value {
    match access {
        Access::Full => json!({ "all": true, "base": "edit", "rules": [] }),
        Access::Limited { base, rules } => json!({ "all": false, "base": base, "rules": rules }),
    }
}

impl State {
    pub fn set_access(&mut self, vault: &VaultId, email: &str, access: Access) {
        if let Some(member) = self
            .vaults
            .get_mut(vault.as_str())
            .and_then(|vault| vault.members.get_mut(email))
        {
            member.access = access;
        }
    }

    pub fn set_role(&mut self, vault: &VaultId, email: &str, role: &str) {
        let vault = self.vaults.get_mut(vault.as_str());
        if let Some(member) = vault.and_then(|vault| vault.members.get_mut(email)) {
            member.role = role.to_owned();
            member.access = access_for(role);
        }
    }

    pub fn set_listed_access(&mut self, vault: &VaultId, email: &str, access: Access) {
        let vault = self.vaults.get_mut(vault.as_str());
        if let Some(member) = vault.and_then(|vault| vault.members.get_mut(email)) {
            member.listed_access = Some(access);
        }
    }

    /// Forgets what opened the vaults for an account, as a password reset without the recovery key
    /// does.
    pub fn drop_keys(&mut self, email: &str) {
        for vault in self.vaults.values_mut() {
            if let Some(member) = vault.members.get_mut(email) {
                member.sealed_key = None;
            }
        }
    }

    pub fn invite(
        &mut self,
        vault: &VaultId,
        email: &str,
        role: &str,
        wrapped_key: &str,
    ) -> (String, String) {
        let number = self.number();
        let invite = Invite {
            id: format!("invite-{number}"),
            token: format!("invite-token-{number}"),
            vault: vault.as_str().to_owned(),
            email: email.to_owned(),
            role: role.to_owned(),
            wrapped_key: wrapped_key.to_owned(),
            grants: Vec::new(),
            is_accepted: false,
        };
        let ids = (invite.id.clone(), invite.token.clone());
        self.invites.push(invite);
        ids
    }

    pub fn vault_route(&mut self, asked: &Asked, rest: &[&str], caller: &Caller) -> Answer {
        let body = asked.body();
        match (asked.method, rest) {
            (Method::Get, [""]) => {
                let vaults: Vec<_> = self
                    .vaults
                    .iter()
                    .filter_map(|(id, vault)| {
                        let member = vault.members.get(&caller.email)?;
                        let mut described = vault.describe(id, member);
                        if self.rules.leads_in && asked.query("include") == Some("summary") {
                            described["summary"] = vault.summary(member);
                        }
                        Some(described)
                    })
                    .collect();
                return Answer::json(&json!({ "vaults": vaults }));
            }
            (Method::Post, [""]) => return self.create_vault(&body, caller),
            (Method::Get, ["invites"]) => {
                let invites: Vec<_> = self
                    .invites
                    .iter()
                    .filter(|invite| invite.email == caller.email && !invite.is_accepted)
                    .map(|invite| {
                        json!({
                            "id": invite.id,
                            "vault_id": invite.vault,
                            "vault_name": self.vaults.get(&invite.vault).map(|vault| &vault.name),
                            "role": invite.role,
                            "accepted": false,
                        })
                    })
                    .collect();
                return Answer::json(&json!({ "invites": invites }));
            }
            (Method::Post, ["invites", "accept"]) => return self.accept_invite(&body, caller),
            (_, [_, "agents", ..]) if !self.rules.has_agents => {
                return Answer::error(404, "feature_disabled");
            }
            _ => {}
        }
        let [id, rest @ ..] = rest else {
            return Answer::error(404, "not_found");
        };
        let invites = self.pending_invites(id);
        let keys: IndexMap<String, (String, Value, String, Option<String>)> = self
            .accounts
            .iter()
            .map(|(email, account)| {
                let keys = (
                    account.user_id.clone(),
                    account.public_key.clone(),
                    account.display_name.clone(),
                    account.photo_path(),
                );
                (email.clone(), keys)
            })
            .collect();
        let Some(vault) = self.vaults.get_mut(*id) else {
            return Answer::error(403, "vault_access_denied");
        };
        let Some(member) = vault.members.get(&caller.email).cloned() else {
            return Answer::error(403, "vault_access_denied");
        };
        let account = |email: &str| keys.get(email).cloned().unwrap_or_default();
        let is_manager = matches!(member.role.as_str(), "owner" | "admin");
        let for_managers = |values: Vec<Value>| if is_manager { values } else { Vec::new() };
        match (asked.method, rest) {
            (Method::Get, [""]) => Answer::json(&vault.describe(id, &member)),
            (Method::Delete, [""]) if member.role == "owner" => {
                self.vaults.shift_remove(*id);
                Answer::done()
            }
            (Method::Delete, [""]) => Answer::error(403, "insufficient_role"),
            (Method::Get, ["overview"]) => Answer::json(&json!({
                "vault": vault.describe_settings(id),
                "groups": vault.describe_groups(),
                "access_rules": for_managers(vault.describe_rules()),
                "invites": for_managers(invites),
                "my_role": member.role,
                "my_access": describe_access(member.listed_access.as_ref().unwrap_or(&member.access)),
                "members": vault
                    .members
                    .iter()
                    .map(|(email, member)| json!({
                        "user_id": account(email).0,
                        "role": member.role,
                        "email": email,
                        "display_name": account(email).2,
                        "avatar_url": account(email).3,
                        "has_key": vault.has_key(member),
                        "public_key": account(email).1,
                    }))
                    .collect::<Vec<_>>(),
            })),
            (Method::Get, ["keys", "me"]) => {
                match vault.managed_key.as_ref().or(member.sealed_key.as_ref()) {
                    Some(key) => Answer::json(&json!({ "encrypted_key": key })),
                    None => Answer::error(404, "not_found"),
                }
            }
            (_, ["keys", _]) if vault.managed_key.is_some() => Answer::error(400, "invalid_input"),
            (Method::Get, ["keys", "pending"]) => {
                let pending: Vec<_> = vault
                    .members
                    .iter()
                    .filter(|(_, member)| member.sealed_key.is_none())
                    .map(|(email, member)| {
                        let (user_id, public_key, ..) = account(email);
                        json!({ "user_id": user_id, "role": member.role, "public_key": public_key })
                    })
                    .collect();
                Answer::json(&json!({ "pending": pending }))
            }
            (Method::Put, ["keys", user]) => {
                let target = vault.members.iter_mut().find(|(email, _)| match *user {
                    "me" => **email == caller.email,
                    user => account(email).0 == user,
                });
                match (target, asked.body()["encrypted_key"].as_str()) {
                    (Some((_, member)), Some(key)) => {
                        member.sealed_key = Some(key.to_owned());
                        Answer::done()
                    }
                    _ => Answer::error(404, "not_found"),
                }
            }
            (Method::Post, ["agents", ""]) => {
                let is_sealed = !body["encrypted_vault_key"].is_null();
                match vault.managed_key.is_some() == is_sealed {
                    true => Answer::error(400, "invalid_input"),
                    false => {
                        vault.agents.push(body.clone());
                        Answer::json(&body)
                    }
                }
            }
            (Method::Get, ["agents", ""]) => Answer::json(&json!(vault.agents)),
            (Method::Patch, ["agents", _])
                if !matches!(body["mode"].as_str(), None | Some("read" | "edit")) =>
            {
                Answer::error(400, "invalid_input")
            }
            (Method::Patch, ["agents", agent]) => {
                let mut known = vault.agents.iter_mut();
                let Some(access) = known.find(|known| known["id"] == **agent) else {
                    return Answer::error(404, "not_found");
                };
                for field in ["name", "mode", "all_folders", "folders", "memory_folder"] {
                    if !body[field].is_null() {
                        access[field] = body[field].clone();
                    }
                }
                Answer::json(&*access)
            }
            (Method::Get, ["agents", agent, "changes"]) => vault.agent_changes(agent),
            (Method::Delete, ["agents", agent]) => {
                vault.agents.retain(|known| known["id"] != **agent);
                Answer::done()
            }
            _ => self.sharing_route(asked, id, rest, caller),
        }
    }

    fn create_vault(&mut self, body: &Value, caller: &Caller) -> Answer {
        if self
            .accounts
            .get(&caller.email)
            .is_some_and(|account| account.is_unpaid)
        {
            return Answer::error(402, "subscription_required");
        }
        let id = body["id"].as_str().unwrap_or_default().to_owned();
        if let Some(vault) = self.vaults.get(&id) {
            return match vault.members.get(&caller.email) {
                Some(member) if member.role == "owner" => {
                    Answer::json(&vault.describe(&id, member))
                }
                _ => Answer::error(409, "already_exists"),
            };
        }
        if self.has_no_room_for_a_vault(&caller.email) {
            return Answer::error(403, "limit_reached");
        }
        let managed_key = match body["encryption_mode"].as_str() {
            Some("e2e") => None,
            Some("managed") if body["encrypted_vault_key"].is_null() => {
                Some(Base64::encode_string(&Sha256::digest(&id)))
            }
            _ => return Answer::error(400, "invalid_input"),
        };
        let team = body["team_id"].as_str().map(str::to_owned);
        let is_manager = |team: &str| self.manages_team(team, &caller.email);
        if team.as_deref().is_some_and(|team| !is_manager(team)) {
            return Answer::error(403, "insufficient_role");
        }
        let member = Member::new("owner");
        let mut vault = Vault::new(body["name"].as_str().unwrap_or_default(), managed_key, team);
        let answer = Answer::json(&vault.describe(&id, &member));
        vault.members.insert(caller.email.clone(), member);
        self.vaults.insert(id, vault);
        answer
    }

    /// What anyone with the link sees.
    pub fn preview_invite(&self, token: &str) -> Answer {
        let invite = self.invites.iter().find(|invite| invite.token == token);
        match invite {
            None => Answer::error(404, "not_found"),
            Some(invite) if invite.is_accepted => Answer::error(409, "already_exists"),
            Some(invite) => Answer::json(&json!({
                "vault_name": self.vaults.get(&invite.vault).map(|vault| &vault.name),
                "inviter_name": "Ada",
                "role": invite.role,
                "expires_at": "2030-01-02T03:04:05Z",
                "member_count": self.vaults.get(&invite.vault).map(|vault| vault.members.len()),
                "invitee_email_hint": hint(&invite.email),
                "requires_invitee_email": self.rules.leads_in,
            })),
        }
    }

    pub fn decline_invite(&mut self, token: &str) -> Answer {
        let before = self.invites.len();
        self.invites
            .retain(|invite| invite.token != token || invite.is_accepted);
        match self.invites.len() == before {
            true => Answer::error(404, "not_found"),
            false => Answer::bytes(b"<html></html>".to_vec()),
        }
    }

    fn accept_invite(&mut self, body: &Value, caller: &Caller) -> Answer {
        let found = self.invites.iter_mut().find(|invite| {
            let by_token = body["token"] == *invite.token;
            by_token || (body["invite_id"] == *invite.id && invite.email == caller.email)
        });
        let Some(invite) = found else {
            return Answer::error(404, "not_found");
        };
        if self.rules.leads_in && invite.email != caller.email {
            return Answer::error(403, "invite_wrong_account");
        }
        if invite.is_accepted {
            return Answer::error(409, "already_exists");
        }
        let Some(vault) = self.vaults.get_mut(&invite.vault) else {
            return Answer::error(404, "not_found");
        };
        if vault.members.contains_key(&caller.email) {
            return Answer::error(409, "already_exists");
        }
        invite.is_accepted = true;
        let member = Member::new(&invite.role);
        let mut answer = vault.describe(&invite.vault, &member);
        if body["token"].is_string() {
            answer["encrypted_vault_key"] = json!(invite.wrapped_key);
        }
        vault.members.insert(caller.email.clone(), member);
        let mut teams = self.teams.iter_mut();
        if let Some(team) = teams.find(|team| vault.team.as_ref() == Some(&team.id)) {
            team.join(&caller.email, "member");
        }
        for (path, can_write) in invite.grants.clone() {
            let entry = RuleEntry {
                principal: Principal::User(UserId::new(caller.user_id.as_str())),
                level: if can_write {
                    AccessLevel::Edit
                } else {
                    AccessLevel::View
                },
            };
            match vault.rules.iter_mut().find(|rule| rule.path == path) {
                Some(rule) => rule.entries.push(entry),
                None => vault.rules.push(PathRule {
                    path,
                    restricted: false,
                    entries: vec![entry],
                }),
            }
        }
        let id = invite.vault.clone();
        self.update_access(&id);
        Answer::json(&answer)
    }
}
