//! Server payloads, parsed strictly. A list of files, changes or members keeps its valid entries and
//! reports the others, so one bad entry cannot stop a vault from syncing.

mod account;
mod batch;
mod error;
mod files;
mod sharing;
mod team;
mod template;
mod usage;
mod vault;

pub use account::{
    AccountKeyRecord, Device, PendingVaultKey, Prelogin, Profile, RecoveryRecord, VaultKeyRecord,
    parse_devices, parse_managed_vault_key, parse_pending_vault_keys,
};
pub use batch::{BatchDecoder, BatchFrame, BatchRequest, BatchStatus};
pub use error::{ServerError, ServerErrorKind, SubscriptionBlock};
pub use files::{
    ChangePage, FileVersion, RemoteChange, RemoteChangeKind, RemoteFile, WriteResult,
    parse_changes, parse_event, parse_file, parse_file_list, parse_history, parse_write_result,
};
pub use sharing::{
    NoteShare, SentInvite, VaultSettings, parse_group, parse_note_share, parse_note_shares,
    parse_path_rule, parse_path_rules, parse_sent_invite, parse_vault_settings,
};
pub use team::{
    InvitedVault, Team, TeamInvite, TeamInvitePreview, TeamMember, TeamRole, TeamVault,
    TeamVaultMember, parse_team, parse_team_invite, parse_team_invites, parse_team_members,
    parse_team_vaults, parse_teams,
};
pub use template::{
    PublicTemplate, TemplateAudience, TemplateKind, TemplatePayload, TemplateShare, TemplateStatus,
    parse_public_template, parse_public_templates, parse_template_payload, parse_template_share,
    parse_template_shares,
};
pub use usage::{Cleaned, HistoryUsage, Plan, Quota, Reclaimable, Usage};
pub use vault::{
    Capabilities, EncryptionMode, InvitePreview, Member, Presence, RemoteVault, VaultInvite,
    VaultOverview, VaultSummary, parse_invites, parse_vault, parse_vaults,
};

use language::tr;
use std::{fmt, str::FromStr};

use serde::{Deserialize, Deserializer, de, de::DeserializeOwned};
use thiserror::Error;

use crate::{EncodingError, InvalidContentHash, InvalidSyncPath};

#[derive(Debug, Error)]
pub enum WireError {
    #[error("{}", tr!("the server sent an unexpected payload: {error}", error = .0))]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Path(#[from] InvalidSyncPath),
    #[error(transparent)]
    Hash(#[from] InvalidContentHash),
    #[error(transparent)]
    Encoding(#[from] EncodingError),
    #[error("the event id is not a number")]
    EventId,
    #[error("{}", tr!("the account uses key derivation parameters this version does not support"))]
    UnsupportedKdf,
    #[error("{}", tr!("the server left out the account's key derivation salt"))]
    MissingSalt,
    #[error("{}", tr!("the server left out the access level of a restricted member"))]
    MissingAccessLevel,
    #[error("{}", tr!("a batch frame is larger than allowed"))]
    FrameTooLarge,
    #[error("{}", tr!("the batch response ended in the middle of a frame"))]
    Truncated,
    #[error("{}", tr!("the address answered, but it is not a Pitaya server"))]
    OtherServer,
    #[error("{}", tr!("the server is too old for this version of the app"))]
    ServerTooOld,
    #[error("{}", tr!("this version of the app is too old for the server"))]
    AppTooOld,
}

#[derive(Debug, PartialEq)]
pub struct Listing<T> {
    pub items: Vec<T>,
    pub rejected: Vec<Rejected>,
}

#[derive(Debug)]
pub struct Rejected {
    /// The path or user id exactly as the server sent it.
    pub key: String,
    pub reason: WireError,
}

impl PartialEq for Rejected {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key && self.reason.to_string() == other.reason.to_string()
    }
}

impl<T> Listing<T> {
    fn collect(entries: impl IntoIterator<Item = Result<T, Rejected>>) -> Self {
        let mut listing = Self {
            items: Vec::new(),
            rejected: Vec::new(),
        };
        for entry in entries {
            match entry {
                Ok(item) => listing.items.push(item),
                Err(rejected) => listing.rejected.push(rejected),
            }
        }
        listing
    }
}

/// A list the server sends either bare or wrapped in an object under one key.
fn parse_items<T: DeserializeOwned>(json: &[u8], key: &str) -> Result<Vec<T>, WireError> {
    let value: serde_json::Value = serde_json::from_slice(json)?;
    let items = match value {
        serde_json::Value::Object(mut object) => {
            object.remove(key).unwrap_or(serde_json::Value::Null)
        }
        other => other,
    };
    Ok(serde_json::from_value(items)?)
}

/// Reads `null` and `""`, which the server uses for an absent value, as `None`.
pub(crate) fn optional<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr<Err: fmt::Display>,
{
    Option::<String>::deserialize(deserializer)?
        .filter(|text| !text.is_empty())
        .map(|text| text.parse().map_err(de::Error::custom))
        .transpose()
}

pub(crate) fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}
