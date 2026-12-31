use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::{Listing, Rejected, WireError, null_as_default, optional, parse_items};
use crate::{Group, PathRule, Role, UserId, WrappedShareKey, WrappedVaultKey};

/// What the managers of a vault decide about sharing it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct VaultSettings {
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    /// Only people with an address at one of these can be invited. Empty allows everyone.
    #[serde(default, deserialize_with = "null_as_default")]
    pub allowed_email_domains: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub allow_guests: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    pub allow_public_links: bool,
}

/// An invitation that someone sent and nobody accepted yet.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SentInvite {
    pub id: String,
    #[serde(rename = "invitee_email")]
    pub email: String,
    pub role: Role,
    #[serde(default, deserialize_with = "optional")]
    pub expires_at: Option<String>,
    /// Only the answer to creating an invitation has it.
    #[serde(default, deserialize_with = "optional")]
    pub invite_url: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub encrypted_vault_key: Option<WrappedVaultKey>,
}

/// A note that everyone with its link can read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct NoteShare {
    pub id: String,
    pub file_path: String,
    /// Where the page is, without the key that opens it.
    pub url: String,
    pub wrapped_key: WrappedShareKey,
    /// Who published the note first. They can have left the vault since.
    #[serde(default, deserialize_with = "optional")]
    pub created_by: Option<UserId>,
    /// How often the note was published. While it is 0 the page shows nothing.
    pub revision: u64,
    #[serde(default, deserialize_with = "optional")]
    pub expires_at: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub updated_at: Option<String>,
}

/// Keeps the entries that this version understands. The others are listed with their `key`.
pub(super) fn valid_items<T: DeserializeOwned>(items: Vec<Value>, key: &str) -> Listing<T> {
    Listing::collect(items.into_iter().map(|item| {
        let name = item[key].as_str().unwrap_or_default().to_owned();
        serde_json::from_value(item).map_err(|reason| Rejected {
            key: name,
            reason: reason.into(),
        })
    }))
}

pub fn parse_vault_settings(json: &[u8]) -> Result<VaultSettings, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_sent_invite(json: &[u8]) -> Result<SentInvite, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_group(json: &[u8]) -> Result<Group, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_path_rule(json: &[u8]) -> Result<PathRule, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_note_share(json: &[u8]) -> Result<NoteShare, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_path_rules(json: &[u8]) -> Result<Listing<PathRule>, WireError> {
    Ok(valid_items(parse_items(json, "rules")?, "path"))
}

pub fn parse_note_shares(json: &[u8]) -> Result<Listing<NoteShare>, WireError> {
    Ok(valid_items(parse_items(json, "shares")?, "file_path"))
}
