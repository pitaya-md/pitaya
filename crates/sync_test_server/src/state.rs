use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64ct::{Base64UrlUnpadded, Encoding};
use indexmap::IndexMap;
use serde_json::{Value, json};
use sync::{Access, PathRule};
use sync_client::{Clock, Method, Request};

use crate::{
    Answer, Asked, Faults, TOKEN_LIFE,
    rooms::Ticket,
    teams::{PlanLimits, Team, TeamInvite},
    vaults::access_for,
};

/// What `packages/sync-api` does not settle about the real server.
#[derive(Clone, Debug)]
pub struct Rules {
    pub has_prelogin: bool,
    pub has_batch: bool,
    /// Whether a renamed file stays known as deleted under its old path.
    pub rename_leaves_tombstone: bool,
    /// Whether the versions from before a rename can be downloaded under the new path.
    pub history_follows_rename: bool,
    /// Whether a refresh token works only once.
    pub refresh_rotates: bool,
    /// Whether a new email counts only after its owner opens a link.
    pub confirms_email: bool,
    /// Whether the server has what the onboarding needs beside the sign-in: a summary of each
    /// vault, and invitations for one account.
    pub leads_in: bool,
    pub accepts_accounts: bool,
    /// Whether people can let agents in.
    pub has_agents: bool,
    pub max_upload_bytes: u64,
    /// Without them the server has no plans.
    pub plan_limits: Option<PlanLimits>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            has_prelogin: true,
            has_batch: true,
            rename_leaves_tombstone: true,
            history_follows_rename: true,
            refresh_rotates: true,
            confirms_email: false,
            leads_in: false,
            accepts_accounts: true,
            has_agents: true,
            max_upload_bytes: 50 * 1024 * 1024,
            plan_limits: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: Method,
    /// The path and the query.
    pub target: String,
    pub body: Vec<u8>,
}

#[derive(Clone)]
pub(crate) struct State {
    pub clock: Arc<dyn Clock>,
    pub rules: Rules,
    pub faults: Faults,
    pub offline: Vec<String>,
    pub requests: Vec<Recorded>,
    pub accounts: IndexMap<String, Account>,
    pub access_tokens: IndexMap<String, TokenOwner>,
    pub refresh_tokens: IndexMap<String, TokenOwner>,
    pub devices: IndexMap<String, Device>,
    /// What the browser brings back, and for whom.
    pub codes: IndexMap<String, Code>,
    /// Devices that someone removed, by their refresh tokens.
    pub removed: Vec<String>,
    /// The refresh tokens of deleted accounts.
    pub deleted: Vec<String>,
    pub vaults: IndexMap<String, Vault>,
    pub public_templates: Vec<PublicTemplate>,
    pub invites: Vec<Invite>,
    pub teams: Vec<Team>,
    pub team_invites: Vec<TeamInvite>,
    /// Which note each ticket opens, and for whom.
    pub tickets: IndexMap<String, Ticket>,
    /// What arrived from people who edit a note together.
    pub room_bytes: Vec<u8>,
    next_number: u64,
}

#[derive(Clone, Default)]
pub(crate) struct Account {
    pub user_id: String,
    pub password: String,
    pub display_name: String,
    pub kdf_version: u32,
    pub kdf_salt: Value,
    pub public_key: Value,
    pub encrypted_private_key: Value,
    pub recovery_wrapped_private_key: Value,
    pub is_unpaid: bool,
    pub photo: Option<Vec<u8>>,
}

#[derive(Clone)]
pub(crate) struct Code {
    pub email: String,
    pub challenge: String,
    pub redirect: String,
}

#[derive(Clone)]
pub(crate) struct TokenOwner {
    pub email: String,
    pub device: String,
    pub until: SystemTime,
}

#[derive(Clone)]
pub(crate) struct Device {
    pub email: String,
    pub name: Value,
    pub kind: Value,
}

#[derive(Clone)]
pub(crate) struct Vault {
    pub name: String,
    pub members: IndexMap<String, Member>,
    /// The key that the server keeps itself, which opens the vault for every member.
    pub managed_key: Option<String>,
    pub team: Option<String>,
    pub files: IndexMap<String, File>,
    pub events: Vec<Event>,
    /// Events up to this one are forgotten.
    pub oldest_cursor: u64,
    pub groups: Vec<Group>,
    pub rules: Vec<PathRule>,
    pub allowed_domains: Vec<String>,
    pub allows_guests: bool,
    pub allows_public_links: bool,
    pub shares: Vec<Share>,
    pub templates: Vec<Template>,
    /// The accesses of agents, as the server lists them.
    pub agents: Vec<Value>,
}

/// A note that is on the web.
#[derive(Clone)]
pub(crate) struct Share {
    pub id: String,
    pub path: String,
    pub created_by: String,
    pub wrapped_key: String,
    pub revision: u64,
    pub page: Vec<u8>,
    pub expires_at: Value,
    pub updated_at: SystemTime,
}

/// A template for everyone.
#[derive(Clone)]
pub struct PublicTemplate {
    pub fields: Value,
    pub payload: String,
    pub is_listed: bool,
}

/// A template that a member shared.
#[derive(Clone)]
pub(crate) struct Template {
    pub id: String,
    pub owner: String,
    /// What the member said about it, as it came.
    pub fields: Value,
    pub payload: Value,
    pub version: u64,
    pub updated_at: SystemTime,
}

#[derive(Clone)]
pub(crate) struct Group {
    pub id: String,
    pub name: String,
    pub members: Vec<String>,
}

#[derive(Clone)]
pub(crate) struct Member {
    pub role: String,
    pub access: Access,
    /// What the overview says instead of `access`.
    pub listed_access: Option<Access>,
    pub sealed_key: Option<String>,
}

impl Member {
    /// Someone who cannot open the vault yet.
    pub fn new(role: &str) -> Self {
        Self {
            role: role.to_owned(),
            access: access_for(role),
            listed_access: None,
            sealed_key: None,
        }
    }
}

#[derive(Clone)]
pub(crate) struct File {
    pub version: u64,
    pub deleted: bool,
    /// Whether a rename took its versions to another path.
    pub is_moved: bool,
    pub versions: Vec<Version>,
}

#[derive(Clone)]
pub(crate) struct Version {
    pub number: u64,
    pub body: Vec<u8>,
    pub checksum: String,
    pub device: String,
    pub user: String,
    pub at: SystemTime,
    /// Whether a cleanup took the body.
    pub is_purged: bool,
}

#[derive(Clone)]
pub(crate) struct Event {
    pub id: u64,
    pub kind: &'static str,
    pub path: String,
    pub old_path: Option<String>,
    pub version: u64,
    pub user: String,
    pub device: String,
}

#[derive(Clone)]
pub(crate) struct Invite {
    pub id: String,
    pub token: String,
    pub vault: String,
    pub email: String,
    pub role: String,
    pub wrapped_key: String,
    /// The paths that a guest gets, and whether to write there.
    pub grants: Vec<(String, bool)>,
    pub is_accepted: bool,
}

/// Who sent a request.
pub(crate) struct Caller {
    pub email: String,
    pub user_id: String,
    pub device: String,
    pub at: SystemTime,
}

impl State {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            rules: Rules::default(),
            faults: Faults::default(),
            offline: Vec::new(),
            requests: Vec::new(),
            accounts: IndexMap::new(),
            access_tokens: IndexMap::new(),
            refresh_tokens: IndexMap::new(),
            devices: IndexMap::new(),
            codes: IndexMap::new(),
            removed: Vec::new(),
            deleted: Vec::new(),
            vaults: IndexMap::new(),
            public_templates: Vec::new(),
            invites: Vec::new(),
            teams: Vec::new(),
            team_invites: Vec::new(),
            tickets: IndexMap::new(),
            room_bytes: Vec::new(),
            next_number: 1,
        }
    }

    pub fn number(&mut self) -> u64 {
        self.next_number += 1;
        self.next_number
    }

    pub fn record(&mut self, request: &Request) {
        let after_host = request
            .url
            .splitn(4, '/')
            .nth(3)
            .map(|rest| format!("/{rest}"))
            .unwrap_or_default();
        self.requests.push(Recorded {
            method: request.method,
            target: after_host,
            body: request
                .body
                .as_ref()
                .map(|body| body.to_vec())
                .unwrap_or_default(),
        });
    }

    pub fn has_seen(&self, text: &[u8]) -> bool {
        let contains = |bytes: &[u8]| bytes.windows(text.len()).any(|window| window == text);
        self.requests
            .iter()
            .any(|request| contains(&request.body) || contains(request.target.as_bytes()))
            || contains(&self.room_bytes)
            || self
                .vaults
                .values()
                .flat_map(|vault| vault.files.values())
                .flat_map(|file| &file.versions)
                .any(|version| contains(&version.body))
    }

    pub fn issue_tokens(&mut self, email: &str, device: &str) -> Value {
        let made = self.clock.now();
        let until = made + TOKEN_LIFE;
        let seconds = |at: SystemTime| at.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let claims =
            json!({ "iat": seconds(made), "exp": seconds(until), "n": self.number() }).to_string();
        let access = format!(
            "e30.{}.access-token-signature",
            Base64UrlUnpadded::encode_string(claims.as_bytes())
        );
        let refresh = format!("refresh-token-{}", self.number());
        let owner = TokenOwner {
            email: email.to_owned(),
            device: device.to_owned(),
            until,
        };
        self.access_tokens.insert(access.clone(), owner.clone());
        self.refresh_tokens.insert(refresh.clone(), owner);
        json!({ "access_token": access, "refresh_token": refresh })
    }

    pub fn expire_access_tokens(&mut self) {
        let now = self.clock.now();
        for owner in self.access_tokens.values_mut() {
            owner.until = now - Duration::from_secs(1);
        }
    }

    pub fn revoke_sessions(&mut self) {
        self.access_tokens.clear();
        self.refresh_tokens.clear();
    }

    fn caller(&self, asked: &Asked) -> Option<Caller> {
        let token = asked.header("Authorization")?.strip_prefix("Bearer ")?;
        let owner = self.access_tokens.get(token)?;
        (owner.until > self.clock.now()).then(|| Caller {
            email: owner.email.clone(),
            user_id: self
                .accounts
                .get(&owner.email)
                .map(|account| account.user_id.clone())
                .unwrap_or_default(),
            device: owner.device.clone(),
            at: self.clock.now(),
        })
    }

    pub fn route(&mut self, asked: &Asked) -> Answer {
        let segments: Vec<&str> = asked.segments.iter().map(String::as_str).collect();
        if let Some(answer) = self.open_route(asked, &segments) {
            return answer;
        }
        if let (Method::Get, ["share", "v1", id]) = (asked.method, &*segments) {
            return match self.page_of(id) {
                Some(page) => Answer::bytes(page),
                None => Answer::error(404, "not_found"),
            };
        }
        match (asked.method, &*segments) {
            (Method::Get, ["template", "v1", "market"]) => return self.market(asked),
            (Method::Get, ["template", "v1", slug]) => return self.public_template(slug),
            (Method::Get, ["invites", "v1", token]) => return self.preview_invite(token),
            (Method::Post, ["invite", token, "decline"]) => return self.decline_invite(token),
            _ => {}
        }
        if let Some(answer) = self.open_team_route(asked, &segments) {
            return answer;
        }
        let Some(caller) = self.caller(asked) else {
            return Answer::error(401, "unauthorized");
        };
        match &*segments {
            ["account" | "auth" | "devices", ..] => self.account_route(asked, &segments, &caller),
            ["teams", "v1", rest @ ..] => self.team_route(asked, rest, &caller),
            ["subscription", "v1", "usage"] => self.usage(&caller),
            ["vaults", "v1", rest @ ..] => self.vault_route(asked, rest, &caller),
            ["sync", "v1", "vaults", vault, "collab", "tickets"] => {
                self.create_ticket(asked, vault, &caller)
            }
            ["sync", "v1", "vaults", vault, rest @ ..] => {
                self.sync_route(asked, vault, rest, &caller)
            }
            _ => Answer::error(404, "not_found"),
        }
    }
}
