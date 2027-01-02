use language::tr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64ct::{Base64UrlUnpadded, Encoding};
use serde::{Deserialize, Serialize};
use sync::{DeviceId, UserId};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::Result;
use secrets::{Secret, SecretError, SecretStore};

/// A token this close to its end is renewed before it is used.
const RENEW_BEFORE: Duration = Duration::from_secs(60);
/// Larger than any stored session, so that serializing one never moves it and leaves a copy behind.
const STORED_CAPACITY: usize = 16 * 1024;

/// Everything the client keeps for one server, in one entry of the keychain, so that signing out
/// removes all of it in one step.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Stored {
    pub device_id: DeviceId,
    #[serde(default)]
    pub session: Option<Session>,
    /// The email of the account that someone removed this device from, until the next sign-in.
    #[serde(default)]
    pub removed_from: Option<String>,
    /// The account that this device was signed in to when it was deleted, until the next sign-in.
    #[serde(default)]
    pub deleted_account: Option<DeletedAccount>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedAccount {
    pub user_id: UserId,
    pub email: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Session {
    pub access_token: Secret,
    pub refresh_token: Secret,
    pub user_id: UserId,
    pub email: String,
    #[serde(default)]
    pub display_name: Option<String>,
    /// The private key of the account, which opens its vault keys.
    #[serde(default)]
    pub identity_key: Option<Secret>,
}

impl Stored {
    pub fn new() -> Self {
        Self {
            device_id: new_device_id(),
            session: None,
            removed_from: None,
            deleted_account: None,
        }
    }

    pub fn load(secrets: &dyn SecretStore, name: &str) -> Result<Self> {
        let Some(bytes) = secrets.get(name)? else {
            return Ok(Self::new());
        };
        serde_json::from_slice(&bytes).map_err(|_| {
            SecretError(tr!("the entry holds something this version cannot read").into()).into()
        })
    }

    pub fn save(&self, secrets: &dyn SecretStore, name: &str) -> Result<()> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(STORED_CAPACITY));
        serde_json::to_writer(&mut *bytes, self).map_err(|error| SecretError(error.to_string()))?;
        Ok(secrets.set(name, &bytes)?)
    }
}

pub(crate) fn new_device_id() -> DeviceId {
    DeviceId::new(Uuid::new_v4().to_string())
}

/// Reads the end of a token that is a JWT. A token of another form is used until the server refuses
/// it. `ahead` is how many seconds the clock of this computer is ahead of the server.
pub(crate) fn expires_soon(token: &Secret, now: SystemTime, ahead: f64) -> bool {
    Claims::of(token)
        .is_some_and(|claims| claims.exp < seconds(now) - ahead + RENEW_BEFORE.as_secs_f64())
}

/// How many seconds the clock of this computer is ahead of the server that made the token just now.
pub(crate) fn seconds_ahead(token: &Secret, now: SystemTime) -> f64 {
    let made = Claims::of(token).and_then(|claims| claims.iat);
    made.map_or(0., |made| seconds(now) - made)
}

fn seconds(time: SystemTime) -> f64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    since.as_secs_f64()
}

#[derive(Deserialize)]
struct Claims {
    exp: f64,
    iat: Option<f64>,
}

impl Claims {
    fn of(token: &Secret) -> Option<Self> {
        let payload = token.expose().split('.').nth(1)?;
        let payload = Base64UrlUnpadded::decode_vec(payload.trim_end_matches('=')).ok()?;
        serde_json::from_slice(&payload).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_shows_no_secret() {
        let stored = Stored {
            device_id: new_device_id(),
            session: Some(Session {
                access_token: Secret::new("access-text".to_owned()),
                refresh_token: Secret::new("refresh-text".to_owned()),
                user_id: UserId::new("user"),
                email: "person@example.org".to_owned(),
                display_name: None,
                identity_key: Some(Secret::new("identity-text".to_owned())),
            }),
            removed_from: None,
            deleted_account: None,
        };
        assert!(!format!("{stored:?}").contains("-text"));
    }
}
