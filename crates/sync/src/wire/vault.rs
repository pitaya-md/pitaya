use serde::{Deserialize, Serialize};

use serde_json::Value;

use super::{
    Listing, Rejected, WireError,
    account::{parse_public_key, path_on_server},
    null_as_default, optional, parse_items,
    sharing::{SentInvite, VaultSettings, valid_items},
};
use crate::{
    Access, AccessLevel, AccessRule, Group, PathRule, PublicKey, Role, TeamId, UserId, VaultId,
    WrappedVaultKey,
};

/// Who can read the content of a vault. It never changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncryptionMode {
    /// Only the members, who hold the key sealed for each of them.
    #[default]
    #[serde(rename = "e2e")]
    EndToEnd,
    /// The server too, because it keeps the key and gives it to every member.
    #[serde(rename = "managed")]
    Managed,
}

/// A vault on the server that the account can open.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RemoteVault {
    pub id: VaultId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    #[serde(default = "unknown_role")]
    pub role: Role,
    #[serde(default)]
    pub encryption_mode: EncryptionMode,
    /// How many bytes the server keeps of the vault, with its history. Nothing when it did not say.
    #[serde(default)]
    pub storage_used_bytes: Option<u64>,
    /// Whether the caller can get the key of the vault.
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_key: bool,
    #[serde(default)]
    pub member_count: Option<u32>,
    /// The team that the vault belongs to. A personal vault has none.
    #[serde(default, deserialize_with = "optional")]
    pub team_id: Option<TeamId>,
    /// The vault key wrapped for an invite link. Only the answer to accepting one has it.
    #[serde(default, deserialize_with = "optional")]
    pub encrypted_vault_key: Option<WrappedVaultKey>,
    /// What is in the vault. Only the answer to asking for it has it.
    #[serde(default)]
    pub summary: Option<VaultSummary>,
}

/// What a person sees of a vault before they open it. It counts only what they can read.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct VaultSummary {
    pub note_count: u64,
    /// The current files together. The history is not in it.
    pub content_bytes: u64,
    #[serde(default, deserialize_with = "optional")]
    pub last_change_at: Option<String>,
    /// Whether some member has a key of the vault.
    #[serde(default, deserialize_with = "null_as_default")]
    pub has_member_keys: bool,
}

fn unknown_role() -> Role {
    Role::Unknown
}

pub fn parse_vault(json: &[u8]) -> Result<RemoteVault, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_vaults(json: &[u8]) -> Result<Vec<RemoteVault>, WireError> {
    parse_items(json, "vaults")
}

/// An invitation to a vault that waits for the account to accept it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct VaultInvite {
    pub id: String,
    pub vault_id: VaultId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub vault_name: String,
    #[serde(default, deserialize_with = "optional")]
    pub inviter_name: Option<String>,
    #[serde(default = "unknown_role")]
    pub role: Role,
    #[serde(default, deserialize_with = "null_as_default")]
    pub accepted: bool,
    #[serde(default, deserialize_with = "optional")]
    pub expires_at: Option<String>,
}

pub fn parse_invites(json: &[u8]) -> Result<Vec<VaultInvite>, WireError> {
    parse_items(json, "invites")
}

/// What an invitation link shows to anyone who has it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct InvitePreview {
    #[serde(default, deserialize_with = "null_as_default")]
    pub vault_name: String,
    #[serde(default, deserialize_with = "optional")]
    pub inviter_name: Option<String>,
    #[serde(default = "unknown_role")]
    pub role: Role,
    #[serde(default, deserialize_with = "optional")]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub member_count: Option<u32>,
    /// The first letter and the domain of the address that was invited.
    #[serde(default, deserialize_with = "optional")]
    pub invitee_email_hint: Option<String>,
    /// Whether only the account with that address can accept.
    #[serde(default, deserialize_with = "null_as_default")]
    pub requires_invitee_email: bool,
}

impl InvitePreview {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub user_id: UserId,
    pub role: Role,
    pub email: String,
    pub display_name: String,
    /// The path of the photo on the server.
    pub photo: Option<String>,
    pub has_key: bool,
    pub public_key: Option<PublicKey>,
    pub joined_at: Option<String>,
}

/// Someone who has a note open for live editing, maybe this account on another device.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Presence {
    pub user_id: UserId,
    pub file_path: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub can_write: bool,
}

/// Who shares a vault, what this account may do in it, and who holds the vault key.
#[derive(Debug, PartialEq)]
pub struct VaultOverview {
    pub vault_id: VaultId,
    pub role: Role,
    pub access: Access,
    pub members: Listing<Member>,
    pub settings: VaultSettings,
    pub groups: Listing<Group>,
    /// Only the managers of the vault get the rules and the invitations.
    pub rules: Listing<PathRule>,
    pub invites: Listing<SentInvite>,
    /// Only in notes that this account may read.
    pub presence: Listing<Presence>,
    /// How many bytes the vault can take, when there is a limit.
    pub storage_quota: Option<u64>,
    /// Nothing when the server did not say.
    pub encryption_mode: Option<EncryptionMode>,
    /// The team that the vault belongs to. A personal vault has none.
    pub team: Option<TeamId>,
}

#[derive(Deserialize)]
struct RawOverview {
    vault: RawVault,
    my_role: Role,
    #[serde(default)]
    my_access: Option<RawAccess>,
    #[serde(default, deserialize_with = "null_as_default")]
    members: Vec<RawMember>,
    #[serde(default, deserialize_with = "null_as_default")]
    groups: Vec<Value>,
    #[serde(default, deserialize_with = "null_as_default")]
    access_rules: Vec<Value>,
    #[serde(default, deserialize_with = "null_as_default")]
    invites: Vec<Value>,
    #[serde(default, deserialize_with = "null_as_default")]
    presence: Vec<Value>,
}

#[derive(Deserialize)]
struct RawVault {
    id: VaultId,
    #[serde(flatten)]
    settings: VaultSettings,
    #[serde(default)]
    storage_quota_bytes: Option<u64>,
    #[serde(default)]
    encryption_mode: Option<EncryptionMode>,
    #[serde(default, deserialize_with = "optional")]
    team_id: Option<TeamId>,
}

#[derive(Deserialize)]
struct RawAccess {
    #[serde(default, deserialize_with = "null_as_default")]
    all: bool,
    #[serde(default)]
    base: Option<AccessLevel>,
    #[serde(default, deserialize_with = "null_as_default")]
    rules: Vec<AccessRule>,
}

#[derive(Deserialize)]
struct RawMember {
    user_id: String,
    role: Role,
    #[serde(default, deserialize_with = "null_as_default")]
    email: String,
    #[serde(default, deserialize_with = "null_as_default")]
    display_name: String,
    #[serde(default, rename = "avatar_url", deserialize_with = "path_on_server")]
    photo: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    has_key: bool,
    #[serde(default, deserialize_with = "optional")]
    public_key: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    joined_at: Option<String>,
}

impl VaultOverview {
    /// An access level this version does not know is an error, and so is an unknown role without
    /// one, because reading them as "no access" would make the engine remove files from disk.
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        let raw: RawOverview = serde_json::from_slice(json)?;
        let access = match raw.my_access {
            None => Access::for_role(raw.my_role).ok_or(WireError::MissingAccessLevel)?,
            Some(RawAccess { all: true, .. }) => Access::Full,
            Some(RawAccess { base, rules, .. }) => Access::Limited {
                base: base.ok_or(WireError::MissingAccessLevel)?,
                rules,
            },
        };
        Ok(Self {
            vault_id: raw.vault.id,
            role: raw.my_role,
            access,
            members: Listing::collect(raw.members.into_iter().map(RawMember::parse)),
            settings: raw.vault.settings,
            groups: valid_items(raw.groups, "id"),
            rules: valid_items(raw.access_rules, "path"),
            invites: valid_items(raw.invites, "id"),
            presence: valid_items(raw.presence, "file_path"),
            storage_quota: raw.vault.storage_quota_bytes,
            encryption_mode: raw.vault.encryption_mode,
            team: raw.vault.team_id,
        })
    }
}

impl RawMember {
    fn parse(self) -> Result<Member, Rejected> {
        Ok(Member {
            public_key: parse_public_key(&self.user_id, self.public_key.as_deref())?,
            user_id: UserId::new(self.user_id),
            role: self.role,
            email: self.email,
            display_name: self.display_name,
            photo: self.photo,
            has_key: self.has_key,
            joined_at: self.joined_at,
        })
    }
}

/// The server features and limits the sync engine respects. `None` means no limit was announced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub collab: bool,
    pub guests: bool,
    pub public_links: bool,
    /// Whether the server sends invitations by email.
    pub email: bool,
    /// Whether accounts can have a photo.
    pub photos: bool,
    /// Whether a new email counts only after its owner opens a link.
    pub confirms_email: bool,
    /// Whether a person can sign in on a page of the server.
    pub browser_sign_in: bool,
    /// Whether a person can change the account on a page of the server.
    pub account_page: bool,
    /// Whether the owner of a vault can remove its old versions and deleted files.
    pub history_cleanup: bool,
    pub teams: bool,
    /// Whether an invitation to a team can open some of its vaults.
    pub team_invite_vaults: bool,
    /// Whether the server tells an account when its teams or invitations change.
    pub account_events: bool,
    /// Whether an access of an agent can edit, reach all folders and change later.
    pub agent_editing: bool,
    /// Whether accounts have a plan with limits.
    pub plans: bool,
    /// Whether the server would accept a new account now.
    pub accepts_accounts: bool,
    /// Whether nobody has an account yet.
    pub is_unclaimed: bool,
    pub max_photo_bytes: Option<u64>,
    pub max_upload_bytes: Option<u64>,
    pub max_concurrent_uploads: Option<u64>,
    pub batch_max_items: Option<u64>,
    pub batch_max_bytes: Option<u64>,
}

#[derive(Deserialize)]
struct RawCapabilities {
    product: Option<String>,
    protocol: Option<RawProtocols>,
    features: Option<RawFeatures>,
    #[serde(default, deserialize_with = "null_as_default")]
    limits: RawLimits,
}

/// The versions of the protocol that the server speaks.
#[derive(Deserialize)]
struct RawProtocols {
    min: u64,
    max: u64,
}

#[derive(Default, Deserialize)]
struct RawFeatures {
    #[serde(default, deserialize_with = "null_as_default")]
    collab: bool,
    guests: Option<bool>,
    public_links: Option<bool>,
    email: Option<bool>,
    avatars: Option<bool>,
    #[serde(default, deserialize_with = "null_as_default")]
    email_verification: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    browser_sign_in: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    account_page: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    history_cleanup: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    teams: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    team_invite_vaults: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    account_events: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    agent_editing: bool,
    #[serde(default, deserialize_with = "null_as_default")]
    subscription: bool,
    registration_mode: Option<String>,
    registration_available: Option<bool>,
    #[serde(default, deserialize_with = "null_as_default")]
    first_account: bool,
}

#[derive(Default, Deserialize)]
struct RawLimits {
    avatar_max_bytes: Option<u64>,
    max_upload_bytes: Option<u64>,
    max_concurrent_uploads_per_user: Option<u64>,
    batch_max_items: Option<u64>,
    batch_max_bytes: Option<u64>,
}

impl Capabilities {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        const PRODUCT: &str = "pitaya-sync";
        const PROTOCOL: u64 = 1;
        let raw: RawCapabilities = serde_json::from_slice(json)?;
        let (Some(features), limits) = (raw.features, raw.limits) else {
            return Err(WireError::OtherServer);
        };
        // Older servers do not say what they are.
        if raw.product.is_some_and(|product| product != PRODUCT) {
            return Err(WireError::OtherServer);
        }
        if let Some(protocols) = raw.protocol {
            if protocols.min > PROTOCOL {
                return Err(WireError::AppTooOld);
            }
            if protocols.max < PROTOCOL {
                return Err(WireError::ServerTooOld);
            }
        }
        let is_closed = features.registration_mode.as_deref() == Some("closed");
        let announced = |limit: Option<u64>| limit.filter(|&limit| limit > 0);
        Ok(Self {
            collab: features.collab,
            guests: features.guests.unwrap_or(true),
            public_links: features.public_links.unwrap_or(true),
            email: features.email.unwrap_or(true),
            photos: features.avatars.unwrap_or(true),
            confirms_email: features.email_verification,
            browser_sign_in: features.browser_sign_in,
            account_page: features.account_page,
            history_cleanup: features.history_cleanup,
            teams: features.teams,
            team_invite_vaults: features.team_invite_vaults,
            account_events: features.account_events,
            agent_editing: features.agent_editing,
            plans: features.subscription,
            accepts_accounts: features.registration_available.unwrap_or(!is_closed),
            is_unclaimed: features.first_account,
            max_photo_bytes: announced(limits.avatar_max_bytes),
            max_upload_bytes: announced(limits.max_upload_bytes),
            max_concurrent_uploads: announced(limits.max_concurrent_uploads_per_user),
            batch_max_items: announced(limits.batch_max_items),
            batch_max_bytes: announced(limits.batch_max_bytes),
        })
    }
}
