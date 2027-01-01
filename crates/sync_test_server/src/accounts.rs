use base64ct::{Base64, Base64UrlUnpadded, Encoding};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sync::{AccountKeys, KdfSalt, UserId};
use sync_client::Method;

use url::Url;

use crate::{
    Answer, Asked,
    state::{Account, Caller, Code, Device, State},
};

/// What a person changes on the page of the account.
#[derive(Clone, Debug, Default)]
pub struct AccountChange {
    pub email: Option<String>,
    pub name: Option<String>,
    pub photo: Option<Vec<u8>>,
}

fn challenge(verifier: &str) -> String {
    Base64UrlUnpadded::encode_string(&Sha256::digest(verifier.as_bytes()))
}

/// What the page sends in the place of the password.
fn proof(password: &str, salt: &KdfSalt) -> Option<String> {
    let keys = AccountKeys::derive(password, salt).ok()?;
    Some(keys.auth.to_base64url().to_string())
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_owned()
}

impl State {
    pub fn add_plain_account(&mut self, email: &str, password: &str) -> UserId {
        let user_id = format!("user-{}", self.number());
        self.accounts.insert(
            email.to_owned(),
            Account {
                user_id: user_id.clone(),
                password: password.to_owned(),
                ..Account::default()
            },
        );
        UserId::new(user_id)
    }

    pub fn set_plan(&mut self, email: &str, is_paid: bool) {
        if let Some(account) = self.accounts.get_mut(email) {
            account.is_unpaid = !is_paid;
        }
    }

    /// What works without a session.
    pub fn open_route(&mut self, asked: &Asked, segments: &[&str]) -> Option<Answer> {
        let body = asked.body();
        Some(match (asked.method, segments) {
            (Method::Get, ["meta", "v1", "capabilities"]) => {
                let mut capabilities = json!({
                                   "version": "test",
                                   "features": { "collab": true, "email_verification": self.rules.confirms_email, "teams": true, "browser_sign_in": true, "account_page": true, "history_cleanup": true, "agent_editing": true,
                "team_invite_vaults": true, "subscription": self.rules.plan_limits.is_some() },
                                   "limits": {
                                       "max_upload_bytes": self.rules.max_upload_bytes,
                                       "batch_max_items": 100,
                                   },
                               });
                if self.rules.leads_in {
                    capabilities["product"] = json!("pitaya-sync");
                    let features = &mut capabilities["features"];
                    features["registration_available"] = json!(self.rules.accepts_accounts);
                    features["first_account"] = json!(self.accounts.is_empty());
                }
                Answer::json(&capabilities)
            }
            (Method::Get, ["avatars", "v1", user, _]) => {
                let mut accounts = self.accounts.values();
                let account = accounts.find(|account| account.user_id == *user);
                match account.and_then(|account| account.photo.clone()) {
                    Some(photo) => Answer::bytes(photo),
                    None => Answer::error(404, "not_found"),
                }
            }
            (Method::Post, ["auth", "v1", "prelogin"]) => {
                if !self.rules.has_prelogin {
                    return Some(Answer::error(404, "not_found"));
                }
                let account = self.accounts.get(&text(&body["email"]));
                Answer::json(&json!({
                    "kdf_version": account.map_or(1, |account| account.kdf_version),
                    "kdf_salt": account.map_or(json!("AAAAAAAAAAAAAAAAAAAAAA=="), |account| {
                        account.kdf_salt.clone()
                    }),
                    "kdf": {
                        "algorithm": "argon2id",
                        "memory_kib": 65536,
                        "iterations": 3,
                        "parallelism": 1,
                    },
                }))
            }
            (Method::Post, ["auth", "v1", "register"]) => {
                let email = text(&body["email"]);
                if self.accounts.contains_key(&email) {
                    return Some(Answer::error(409, "email_taken"));
                }
                let user_id = format!("user-{}", self.number());
                let mut account = Account {
                    user_id: user_id.clone(),
                    password: text(&body["password"]),
                    display_name: text(&body["display_name"]),
                    ..Account::default()
                };
                account.set_keys(&body);
                self.accounts.insert(email.clone(), account);
                Answer::json(&json!({ "user_id": user_id, "email": email }))
            }
            (Method::Post, ["auth", "v1", "login"]) => self.log_in(&body),
            (Method::Post, ["auth", "v1", "token"]) => self.trade_code(&body),
            (Method::Post, ["auth", "v1", "token", "refresh"]) => {
                let token = text(&body["refresh_token"]);
                if self.rules.leads_in && self.removed.contains(&token) {
                    return Some(Answer::error(403, "device_revoked"));
                }
                if self.deleted.contains(&token) {
                    return Some(Answer::error(401, "account_deleted"));
                }
                let owner = if self.rules.refresh_rotates {
                    self.refresh_tokens.shift_remove(&token)
                } else {
                    self.refresh_tokens.get(&token).cloned()
                };
                match owner {
                    Some(owner) => Answer::json(&self.issue_tokens(&owner.email, &owner.device)),
                    None => Answer::error(401, "invalid_refresh_token"),
                }
            }
            (Method::Post, ["auth", "v1", "agent-token"]) => self.let_agent_in(&body),
            (Method::Post, ["account", "v1", "password", "reset", "prepare"]) => {
                match self.accounts.get(&text(&body["token"])) {
                    Some(account) => Answer::json(&json!({
                        "public_key": account.public_key,
                        "recovery_wrapped_private_key": account.recovery_wrapped_private_key,
                    })),
                    None => Answer::error(400, "invalid_token"),
                }
            }
            (Method::Post, ["account", "v1", "password", "reset"]) => {
                let email = text(&body["token"]);
                match self.accounts.get_mut(&email) {
                    Some(account) => {
                        account.password = text(&body["password"]);
                        let is_new = account.public_key != body["public_key"];
                        account.set_keys(&body);
                        if is_new {
                            self.drop_keys(&email);
                        }
                        self.revoke_sessions();
                        Answer::done()
                    }
                    None => Answer::error(400, "invalid_token"),
                }
            }
            _ => return None,
        })
    }

    fn log_in(&mut self, body: &Value) -> Answer {
        let email = text(&body["email"]);
        let Some(account) = self.accounts.get(&email) else {
            return Answer::error(401, "invalid_credentials");
        };
        if account.password != text(&body["password"]) {
            return Answer::error(401, "invalid_credentials");
        }
        self.open_session(&email, body)
    }

    fn trade_code(&mut self, body: &Value) -> Answer {
        let sent = text(&body["code"]);
        let Some(code) = self.codes.get(&sent).cloned() else {
            return Answer::error(400, "code_invalid");
        };
        let is_right = code.challenge == challenge(&text(&body["code_verifier"]))
            && body["redirect_uri"] == *code.redirect;
        let answer = match is_right {
            true => self.open_session(&code.email, body),
            false => Answer::error(400, "code_invalid"),
        };
        if !is_right || answer.status == 200 {
            self.codes.shift_remove(&sent);
        }
        answer
    }

    pub fn browse(&mut self, page: &Url, email: &str, password: &str) -> Option<String> {
        let asked = |name: &str| {
            let mut pairs = page.query_pairs();
            let pair = pairs.find(|(key, _)| key == name);
            pair.map(|(_, value)| value.into_owned())
        };
        let redirect = asked("redirect_uri")?;
        let is_page = page.path().ends_with("/sign-in")
            && asked("code_challenge_method")? == "S256"
            && (redirect == "pitaya://sign-in"
                || redirect.starts_with("http://127.0.0.1:") && redirect.ends_with("/signed-in"));
        if !is_page {
            return None;
        }
        if asked("mode").as_deref() == Some("register") {
            if !self.rules.accepts_accounts || self.accounts.contains_key(email) {
                return None;
            }
            let salt = KdfSalt::generate().ok()?;
            let account = Account {
                user_id: format!("user-{}", self.number()),
                password: proof(password, &salt)?,
                kdf_version: 1,
                kdf_salt: json!(salt),
                ..Account::default()
            };
            self.accounts.insert(email.to_owned(), account);
        }
        let account = self.accounts.get(email)?;
        let salt = serde_json::from_value(account.kdf_salt.clone()).ok()?;
        if account.password != proof(password, &salt)? {
            return None;
        }
        let code = format!("code-{}", self.number());
        let state = asked("state")?;
        let kept = Code {
            email: email.to_owned(),
            challenge: asked("code_challenge")?,
            redirect: redirect.clone(),
        };
        self.codes.insert(code.clone(), kept);
        Some(format!("{redirect}?code={code}&state={state}"))
    }

    fn open_session(&mut self, email: &str, body: &Value) -> Answer {
        let device = text(&body["device_id"]);
        let Some(account) = self.accounts.get(email).cloned() else {
            return Answer::error(401, "invalid_credentials");
        };
        if self
            .devices
            .get(&device)
            .is_some_and(|known| known.email != email)
        {
            return Answer::error(409, "device_conflict");
        }
        if !self.devices.contains_key(&device) && self.has_no_room_for_a_device(email) {
            return Answer::error(403, "limit_reached");
        }
        self.devices.insert(
            device.clone(),
            Device {
                email: email.to_owned(),
                name: body["device_name"].clone(),
                kind: body["device_type"].clone(),
            },
        );
        let mut answer = self.issue_tokens(email, &device);
        answer["user"] = json!({
            "user_id": account.user_id,
            "email": email,
            "display_name": account.display_name,
            "kdf_version": account.kdf_version,
            "public_key": account.public_key,
            "encrypted_private_key": account.encrypted_private_key,
        });
        Answer::json(&answer)
    }

    pub fn account_route(&mut self, asked: &Asked, segments: &[&str], caller: &Caller) -> Answer {
        let body = asked.body();
        if let ["devices", "v1", rest @ ..] = segments {
            return self.device_route(asked, rest, caller);
        }
        if segments == ["auth", "v1", "logout"] {
            let everywhere = body["all_devices"] == true;
            let stays = |email: &str, device: &str| {
                email != caller.email || (!everywhere && device != caller.device)
            };
            self.access_tokens
                .retain(|_, owner| stays(&owner.email, &owner.device));
            self.refresh_tokens
                .retain(|_, owner| stays(&owner.email, &owner.device));
            return Answer::done();
        }
        if segments == ["account", "v1", "me", ""]
            && let Some(answer) = self.profile(&caller.email)
        {
            return answer;
        }
        if segments == ["account", "v1", "page-link"] {
            let code = format!("page-{}", self.number());
            return Answer::json(&json!({ "code": code, "expires_in": 60 }));
        }
        let Some(account) = self.accounts.get_mut(&caller.email) else {
            return Answer::error(401, "unauthorized");
        };
        let proves_password = account.password == text(&body["current_password"]);
        match (asked.method, segments) {
            (Method::Get, ["account", "v1", "me", "keys"]) => Answer::json(&json!({
                "kdf_version": account.kdf_version,
                "kdf_salt": account.kdf_salt,
                "public_key": account.public_key,
                "encrypted_private_key": account.encrypted_private_key,
                "has_recovery": !account.recovery_wrapped_private_key.is_null(),
            })),
            (Method::Get, ["account", "v1", "me", "recovery"])
                if !account.recovery_wrapped_private_key.is_null() =>
            {
                Answer::json(&json!({
                    "public_key": account.public_key,
                    "recovery_wrapped_private_key": account.recovery_wrapped_private_key,
                }))
            }
            (Method::Put, _) if !proves_password => Answer::error(401, "invalid_credentials"),
            (Method::Put, ["account", "v1", "me", "keys"])
                if body["only_if_missing"] == true && !account.public_key.is_null() =>
            {
                Answer::error(409, "keys_exist")
            }
            (Method::Put, ["account", "v1", "me", "keys"]) => {
                account.password = text(&body["password"]);
                account.set_keys(&body);
                Answer::done()
            }
            (Method::Put, ["account", "v1", "me", "password"]) => {
                account.password = text(&body["new_password"]);
                account.kdf_salt = body["kdf_salt"].clone();
                account.encrypted_private_key = body["encrypted_private_key"].clone();
                Answer::done()
            }
            _ => Answer::error(404, "not_found"),
        }
    }

    fn profile(&self, email: &str) -> Option<Answer> {
        let account = self.accounts.get(email)?;
        Some(Answer::json(&json!({
            "id": account.user_id,
            "email": email,
            "display_name": account.display_name,
            "avatar_url": account.photo_path(),
            "email_verified": self.rules.confirms_email,
        })))
    }

    pub fn change_account(&mut self, email: &str, change: AccountChange) {
        let Some(mut account) = self.accounts.shift_remove(email) else {
            return;
        };
        account.display_name = change.name.unwrap_or(account.display_name);
        account.photo = change.photo.or(account.photo);
        let next = change.email.unwrap_or_else(|| email.to_owned());
        self.accounts.insert(next.clone(), account);
        for vault in self.vaults.values_mut() {
            if let Some(member) = vault.members.shift_remove(email) {
                vault.members.insert(next.clone(), member);
            }
        }
        let tokens = self.access_tokens.values_mut();
        let tokens = tokens.chain(self.refresh_tokens.values_mut());
        let owners = tokens.map(|token| &mut token.email);
        let owners = owners.chain(self.devices.values_mut().map(|device| &mut device.email));
        for owner in owners.filter(|owner| *owner == email) {
            owner.clone_from(&next);
        }
    }

    pub fn delete_account(&mut self, email: &str) {
        self.accounts.shift_remove(email);
        self.access_tokens.retain(|_, owner| owner.email != email);
        self.devices.retain(|_, device| device.email != email);
        let ended = self.refresh_tokens.iter();
        let ended = ended.filter(|(_, owner)| owner.email == email);
        self.deleted.extend(ended.map(|(token, _)| token.clone()));
        self.refresh_tokens.retain(|_, owner| owner.email != email);
    }

    /// The agent acts for the first member of the vault. Its folders are not checked here.
    fn let_agent_in(&mut self, body: &Value) -> Answer {
        let auth = Base64UrlUnpadded::decode_vec(&text(&body["auth"])).unwrap_or_default();
        let hash = Base64::encode_string(&Sha256::digest(auth));
        let found = self.vaults.iter().find_map(|(id, vault)| {
            let mut agents = vault.agents.iter();
            let access =
                agents.find(|known| known["id"] == body["id"] && known["auth_hash"] == *hash)?;
            let (email, _) = vault.members.first()?;
            Some((
                id.clone(),
                vault.managed_key.clone(),
                access.clone(),
                email.clone(),
            ))
        });
        let Some((vault, managed_key, access, email)) = found else {
            return Answer::error(401, "agent_access_invalid");
        };
        let tokens = self.issue_tokens(&email, &text(&body["id"]));
        Answer::json(&json!({
            "access_token": tokens["access_token"],
            "expires_in": 900,
            "vault_id": vault,
            "mode": access["mode"].as_str().unwrap_or("read"),
            "all_folders": access["all_folders"].as_bool().unwrap_or(false),
            "folders": access["folders"],
            "memory_folder": access["memory_folder"],
            "encrypted_vault_key": match managed_key {
                Some(key) => json!(key),
                None => access["encrypted_vault_key"].clone(),
            },
        }))
    }

    fn device_route(&mut self, asked: &Asked, rest: &[&str], caller: &Caller) -> Answer {
        let entry = |id: &str, device: &Device| {
            json!({
                "id": id,
                "device_name": device.name,
                "device_type": device.kind,
                "is_current": id == caller.device,
                "revoked": false,
            })
        };
        let own = |device: &Device| device.email == caller.email;
        match (asked.method, rest) {
            (Method::Get, [""]) => Answer::json(&json!({
                "devices": self
                    .devices
                    .iter()
                    .filter(|(_, device)| own(device))
                    .map(|(id, device)| entry(id, device))
                    .collect::<Vec<_>>(),
            })),
            (Method::Delete, [id]) => {
                self.devices.shift_remove(*id);
                self.access_tokens.retain(|_, owner| owner.device != *id);
                let ended = self.refresh_tokens.iter();
                let ended = ended.filter(|(_, owner)| owner.device == *id);
                self.removed.extend(ended.map(|(token, _)| token.clone()));
                self.refresh_tokens.retain(|_, owner| owner.device != *id);
                Answer::done()
            }
            _ => Answer::error(404, "not_found"),
        }
    }
}

impl Account {
    pub fn photo_path(&self) -> Option<String> {
        let photo = self.photo.as_ref()?;
        Some(format!("/avatars/v1/{}/{}.jpg", self.user_id, photo.len()))
    }

    fn set_keys(&mut self, body: &Value) {
        self.kdf_version = u32::from(body["kdf_salt"].is_string());
        self.kdf_salt = body["kdf_salt"].clone();
        self.public_key = body["public_key"].clone();
        self.encrypted_private_key = body["encrypted_private_key"].clone();
        self.recovery_wrapped_private_key = body["recovery_wrapped_private_key"].clone();
    }
}
