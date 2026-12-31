use serde_json::{Value, json};
use sync_client::Method;

use crate::{
    Answer, Asked,
    state::{Caller, Member, State},
    vaults::access_for,
};

const EXPIRES_AT: &str = "2030-01-02T03:04:05Z";

#[derive(Clone)]
pub(crate) struct Team {
    pub id: String,
    pub name: String,
    pub image: Option<Vec<u8>>,
    /// The email and the role of each person.
    pub members: Vec<(String, String)>,
}

#[derive(Clone)]
pub(crate) struct TeamInvite {
    pub id: String,
    pub token: String,
    pub team: String,
    pub email: String,
    pub role: String,
    /// The id of each vault that opens with it, and the role there.
    pub vaults: Vec<(String, String)>,
}

/// How much an account can own.
#[derive(Clone, Copy, Debug)]
pub struct PlanLimits {
    pub bytes: u64,
    pub vaults: usize,
    pub devices: usize,
}

impl Team {
    fn role_of(&self, email: &str) -> Option<&str> {
        let mut members = self.members.iter();
        members
            .find(|(known, _)| known == email)
            .map(|(_, role)| role.as_str())
    }

    pub fn join(&mut self, email: &str, role: &str) {
        if self.role_of(email).is_none() {
            self.members.push((email.to_owned(), role.to_owned()));
        }
    }

    fn owner(&self) -> &str {
        let mut members = self.members.iter();
        members
            .find(|(_, role)| role == "owner")
            .map_or("", |(email, _)| email)
    }
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl State {
    fn user_id(&self, email: &str) -> &str {
        self.accounts
            .get(email)
            .map_or("", |account| account.user_id.as_str())
    }

    pub fn manages_team(&self, id: &str, email: &str) -> bool {
        let mut teams = self.teams.iter();
        let team = teams.find(|team| team.id == id);
        let role = team.and_then(|team| team.role_of(email));
        matches!(role, Some("owner" | "admin"))
    }

    fn describe_team(&self, team: &Team, email: &str) -> Value {
        json!({
            "id": team.id,
            "name": team.name,
            "owner_id": self.user_id(team.owner()),
            "image_url": team
                .image
                .as_ref()
                .map(|image| format!("/team-images/v1/{}/{}.jpg", team.id, image.len())),
            "role": team.role_of(email),
        })
    }

    fn describe_team_invite(&self, invite: &TeamInvite) -> Value {
        let team = self.teams.iter().find(|team| team.id == invite.team);
        let vaults = invite.vaults.iter().filter_map(|(id, role)| {
            let vault = self.vaults.get(id)?;
            Some(json!({
                "vault_id": id,
                "name": vault.name,
                "role": role,
                "encryption_mode": vault.encryption_mode(),
            }))
        });
        let vaults: Vec<_> = vaults.collect();
        json!({
            "id": invite.id,
            "team_id": invite.team,
            "team_name": team.map(|team| &team.name),
            "inviter_name": "Ada",
            "invitee_email": invite.email,
            "role": invite.role,
            "vaults": vaults,
            "expires_at": EXPIRES_AT,
        })
    }

    /// What works without a session.
    pub fn open_team_route(&self, asked: &Asked, segments: &[&str]) -> Option<Answer> {
        match (asked.method, segments) {
            (Method::Get, ["team-images", "v1", id, _]) => {
                let team = self.teams.iter().find(|team| team.id == *id);
                Some(match team.and_then(|team| team.image.clone()) {
                    Some(image) => Answer::bytes(image),
                    None => Answer::error(404, "not_found"),
                })
            }
            (Method::Get, ["team-invites", "v1", token]) => {
                let invite = self.team_invites.iter().find(|known| known.token == *token);
                let Some(invite) = invite else {
                    return Some(Answer::error(404, "not_found"));
                };
                let mut answer = self.describe_team_invite(invite);
                let team = self.teams.iter().find(|team| team.id == invite.team);
                answer["member_count"] = json!(team.map(|team| team.members.len()));
                Some(Answer::json(&answer))
            }
            _ => None,
        }
    }

    pub fn team_route(&mut self, asked: &Asked, rest: &[&str], caller: &Caller) -> Answer {
        let body = asked.body();
        match (asked.method, rest) {
            (Method::Get, [""]) => {
                let teams = self.teams.iter();
                let teams = teams.filter(|team| team.role_of(&caller.email).is_some());
                let teams = teams.map(|team| self.describe_team(team, &caller.email));
                return Answer::json(&teams.collect());
            }
            (Method::Post, [""]) => {
                let team = Team {
                    id: format!("team-{}", self.number()),
                    name: text(&body["name"]),
                    image: None,
                    members: vec![(caller.email.clone(), "owner".to_owned())],
                };
                let answer = self.describe_team(&team, &caller.email);
                self.teams.push(team);
                return Answer::json(&answer);
            }
            (Method::Get, ["invites"]) => {
                let invites = self.team_invites.iter();
                let invites = invites.filter(|invite| invite.email == caller.email);
                let invites = invites.map(|invite| self.describe_team_invite(invite));
                return Answer::json(&invites.collect());
            }
            (Method::Post, ["invites", answer]) => {
                return self.answer_team_invite(&body, *answer == "accept", caller);
            }
            _ => {}
        }
        let [id, rest @ ..] = rest else {
            return Answer::error(404, "not_found");
        };
        let Some(at) = self.teams.iter().position(|team| team.id == *id) else {
            return Answer::error(403, "vault_access_denied");
        };
        let Some(role) = self.teams[at].role_of(&caller.email).map(str::to_owned) else {
            return Answer::error(403, "vault_access_denied");
        };
        let is_manager = matches!(role.as_str(), "owner" | "admin");
        let is_leaving = asked.method == Method::Delete
            && matches!(rest, ["members", user] if *user == caller.user_id);
        let is_for_owner = matches!(
            (asked.method, rest),
            (Method::Delete, [""]) | (Method::Patch, ["members", _])
        );
        let is_reading =
            asked.method == Method::Get && matches!(rest, ["" | "members" | "vaults", ..]);
        if (is_for_owner && role != "owner") || !(is_manager || is_reading || is_leaving) {
            return Answer::error(403, "insufficient_role");
        }
        match (asked.method, rest) {
            (Method::Get, [""]) => {}
            (Method::Patch, [""]) => self.teams[at].name = text(&body["name"]),
            (Method::Delete, [""]) => {
                self.teams.remove(at);
                for vault in self.vaults.values_mut() {
                    vault.team.take_if(|team| team == id);
                }
                return Answer::done();
            }
            (Method::Put, ["image"]) => {
                self.teams[at].image = asked.request.body.as_ref().map(|body| body.to_vec());
            }
            (Method::Delete, ["image"]) => {
                self.teams[at].image = None;
                return Answer::done();
            }
            (Method::Get, ["members", ""]) => {
                let members = self.teams[at].members.iter().filter_map(|(email, role)| {
                    let account = self.accounts.get(email)?;
                    Some(json!({
                        "user_id": account.user_id,
                        "email": email,
                        "display_name": account.display_name,
                        "avatar_url": account.photo_path(),
                        "role": role,
                    }))
                });
                return Answer::json(&members.collect());
            }
            (method, ["members", user]) => return self.change_team_member(at, user, method, &body),
            (Method::Get, ["vaults", ""]) => {
                if asked.query("include") == Some("members") && !is_manager {
                    return Answer::error(403, "insufficient_role");
                }
                let vaults = self.vaults.iter().filter_map(|(id, vault)| {
                    if vault.team.as_ref() != Some(&self.teams[at].id) {
                        return None;
                    }
                    let member = vault.members.get(&caller.email);
                    if member.is_none() && !is_manager {
                        return None;
                    }
                    let owner = vault.members.iter().find(|(_, one)| one.role == "owner");
                    let owner = owner.map(|(email, _)| self.user_id(email));
                    let names_members = asked.query("include") == Some("members");
                    let members = names_members.then(|| {
                        let members = vault.members.iter().filter_map(|(email, member)| {
                            let account = self.accounts.get(email)?;
                            Some(json!({
                                "user_id": account.user_id,
                                "email": email,
                                "display_name": account.display_name,
                                "avatar_url": account.photo_path(),
                                "role": member.role,
                                "has_key": vault.has_key(member),
                            }))
                        });
                        members.collect::<Vec<_>>()
                    });
                    Some(json!({
                        "id": id,
                        "name": vault.name,
                        "owner_id": owner,
                        "encryption_mode": vault.encryption_mode(),
                        "role": member.map(|member| &member.role),
                        "member_count": vault.members.len(),
                        "storage_used_bytes": vault.stored_bytes(),
                        "members": members,
                    }))
                });
                return Answer::json(&vaults.collect());
            }
            (Method::Post, ["vaults", vault, "members"]) => {
                return self.add_to_team_vault(at, vault, &body);
            }
            (method @ (Method::Patch | Method::Delete), ["vaults", vault, "members", user]) => {
                let role = (method == Method::Patch).then(|| text(&body["role"]));
                return self.change_team_vault_member(at, vault, user, role, caller);
            }
            (Method::Get, ["invites", ""]) => {
                let invites = self.team_invites.iter();
                let invites = invites.filter(|invite| invite.team == *id);
                let invites = invites.map(|invite| self.describe_team_invite(invite));
                return Answer::json(&invites.collect());
            }
            (Method::Post, ["invites", ""]) => return self.invite_to_team(at, &body),
            (Method::Delete, ["invites", invite]) => {
                self.team_invites.retain(|known| known.id != *invite);
                return Answer::done();
            }
            _ => return Answer::error(404, "not_found"),
        }
        Answer::json(&self.describe_team(&self.teams[at], &caller.email))
    }

    fn change_team_member(
        &mut self,
        at: usize,
        user: &str,
        method: Method,
        body: &Value,
    ) -> Answer {
        let email = self.email_of(user).unwrap_or_default();
        let team = &mut self.teams[at];
        let owner = team.owner().to_owned();
        let Some(place) = team.members.iter().position(|(known, _)| *known == email) else {
            return Answer::error(404, "not_found");
        };
        if email == owner {
            return Answer::error(400, "invalid_input");
        }
        if method == Method::Patch {
            team.members[place].1 = text(&body["role"]);
            return Answer::json(&json!({ "status": "updated" }));
        }
        team.members.remove(place);
        let id = team.id.clone();
        for vault in self.vaults.values_mut() {
            if vault.team.as_ref() != Some(&id) {
                continue;
            }
            let Some(gone) = vault.members.shift_remove(&email) else {
                continue;
            };
            if gone.role == "owner" {
                let heir = vault.members.entry(owner.clone());
                let heir = heir.or_insert_with(|| Member::new("owner"));
                "owner".clone_into(&mut heir.role);
                heir.access = access_for("owner");
            }
        }
        Answer::done()
    }

    fn add_to_team_vault(&mut self, at: usize, vault: &str, body: &Value) -> Answer {
        let email = self
            .email_of(&text(&body["user_id"]))
            .filter(|email| self.teams[at].role_of(email).is_some());
        let Some(email) = email else {
            return Answer::error(400, "invalid_input");
        };
        let team = self.teams[at].id.clone();
        let Some(vault) = self.vaults.get_mut(vault) else {
            return Answer::error(404, "not_found");
        };
        if vault.team != Some(team) {
            return Answer::error(404, "not_found");
        }
        if vault.members.contains_key(&email) {
            return Answer::error(409, "already_exists");
        }
        let member = Member::new(&text(&body["role"]));
        vault.members.insert(email, member);
        Answer::done()
    }

    /// Without a role the person leaves the vault.
    fn change_team_vault_member(
        &mut self,
        at: usize,
        vault: &str,
        user: &str,
        role: Option<String>,
        caller: &Caller,
    ) -> Answer {
        let email = self.email_of(user).unwrap_or_default();
        let team = &self.teams[at];
        let vault = self.vaults.get_mut(vault);
        let vault = vault.filter(|vault| vault.team.as_ref() == Some(&team.id));
        let Some(vault) = vault else {
            return Answer::error(404, "not_found");
        };
        let is_manager = matches!(team.role_of(&email), Some("owner" | "admin"));
        let is_allowed = team.owner() == caller.email || user == caller.user_id || !is_manager;
        let Some(member) = vault.members.get_mut(&email) else {
            return Answer::error(404, "not_found");
        };
        if member.role == "owner" || !is_allowed {
            return Answer::error(403, "insufficient_role");
        }
        match role {
            Some(role) => {
                member.access = access_for(&role);
                member.role = role;
                Answer::json(&json!({ "status": "updated" }))
            }
            None => {
                vault.members.shift_remove(&email);
                Answer::done()
            }
        }
    }

    fn invite_to_team(&mut self, at: usize, body: &Value) -> Answer {
        let email = text(&body["invitee_email"]).to_lowercase();
        let (id, team) = (text(&body["id"]), self.teams[at].id.clone());
        let is_pending =
            |known: &TeamInvite| known.team == team && known.email == email && known.id != id;
        if self.teams[at].role_of(&email).is_some() || self.team_invites.iter().any(is_pending) {
            return Answer::error(409, "already_exists");
        }
        let asked = body["vaults"].as_array().into_iter().flatten();
        let vaults: Vec<_> = asked
            .map(|vault| (text(&vault["vault_id"]), text(&vault["role"])))
            .collect();
        let is_of_team = |(id, _): &(String, String)| {
            let vault = self.vaults.get(id);
            vault.is_some_and(|vault| vault.team.as_ref() == Some(&team))
        };
        if !vaults.iter().all(is_of_team) {
            return Answer::error(404, "not_found");
        }
        let token = format!("team-token-{}", self.number());
        self.team_invites.retain(|known| known.id != id);
        let invite = TeamInvite {
            id,
            token: token.clone(),
            team,
            email,
            role: text(&body["role"]),
            vaults,
        };
        let mut answer = self.describe_team_invite(&invite);
        answer["invite_token"] = json!(token);
        answer["invite_url"] = json!(format!("https://sync.invalid/team-invite/{token}"));
        self.team_invites.push(invite);
        Answer::json(&answer)
    }

    fn answer_team_invite(&mut self, body: &Value, accepts: bool, caller: &Caller) -> Answer {
        let found = self.team_invites.iter().position(|invite| {
            let by_token = body["token"] == *invite.token;
            by_token || (body["invite_id"] == *invite.id && invite.email == caller.email)
        });
        let Some(found) = found else {
            return Answer::error(404, "not_found");
        };
        let invite = self.team_invites.remove(found);
        if !accepts {
            return Answer::done();
        }
        let Some(team) = self.teams.iter_mut().find(|team| team.id == invite.team) else {
            return Answer::error(404, "not_found");
        };
        team.join(&caller.email, &invite.role);
        let team = team.clone();
        for (id, role) in invite.vaults {
            if let Some(vault) = self.vaults.get_mut(&id) {
                let member = vault.members.entry(caller.email.clone());
                member.or_insert_with(|| Member::new(&role));
            }
        }
        Answer::json(&self.describe_team(&team, &caller.email))
    }

    fn owned_vaults(&self, email: &str) -> (usize, u64) {
        let owned = self.vaults.values().filter(|vault| {
            let member = vault.members.get(email);
            member.is_some_and(|member| member.role == "owner")
        });
        owned.fold((0, 0), |(count, bytes), vault| {
            (count + 1, bytes + vault.stored_bytes() as u64)
        })
    }

    fn devices_of(&self, email: &str) -> usize {
        let devices = self.devices.values();
        devices.filter(|device| device.email == email).count()
    }

    pub fn has_no_room_for_a_vault(&self, email: &str) -> bool {
        let limits = self.rules.plan_limits;
        limits.is_some_and(|limits| self.owned_vaults(email).0 >= limits.vaults)
    }

    pub fn has_no_room_for_a_device(&self, email: &str) -> bool {
        let limits = self.rules.plan_limits;
        limits.is_some_and(|limits| self.devices_of(email) >= limits.devices)
    }

    /// Whether the owner of a vault has no space for that much more.
    pub fn is_full(&self, vault: &str, incoming: usize) -> bool {
        let (Some(limits), Some(vault)) = (self.rules.plan_limits, self.vaults.get(vault)) else {
            return false;
        };
        let mut members = vault.members.iter();
        let owner = members.find(|(_, member)| member.role == "owner");
        owner.is_some_and(|(owner, _)| self.owned_vaults(owner).1 + incoming as u64 > limits.bytes)
    }

    pub fn usage(&self, caller: &Caller) -> Answer {
        let Some(limits) = self.rules.plan_limits else {
            return Answer::error(404, "not_found");
        };
        let (vaults, bytes) = self.owned_vaults(&caller.email);
        Answer::json(&json!({
            "plan": "free",
            "storage_used_bytes": bytes,
            "storage_limit_bytes": limits.bytes,
            "vaults_owned": vaults,
            "vaults_limit": limits.vaults,
            "devices": self.devices_of(&caller.email),
            "devices_limit": limits.devices,
        }))
    }
}
