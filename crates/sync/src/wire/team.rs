use serde::{Deserialize, Serialize};

use super::{
    EncryptionMode, Listing, WireError, account::path_on_server, null_as_default, optional,
    parse_items, sharing::valid_items,
};
use crate::{Role, TeamId, UserId, VaultId};

/// What a person may do with a team. It says nothing about the vaults of the team, which have
/// members of their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TeamRole {
    Owner,
    Admin,
    Member,
    #[serde(other)]
    Unknown,
}

impl TeamRole {
    /// Whether it invites and removes people, and creates the vaults of the team.
    pub fn is_manager(self) -> bool {
        matches!(self, Self::Owner | Self::Admin)
    }
}

/// People who share vaults.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Team {
    pub id: TeamId,
    pub name: String,
    /// Pays for the vaults and gets those of a person who leaves.
    pub owner_id: UserId,
    /// The path of the picture on the server.
    #[serde(default, rename = "image_url", deserialize_with = "path_on_server")]
    pub image: Option<String>,
    /// What the caller is in the team.
    pub role: TeamRole,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TeamMember {
    pub user_id: UserId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub email: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub display_name: String,
    /// The path of the photo on the server.
    #[serde(default, rename = "avatar_url", deserialize_with = "path_on_server")]
    pub photo: Option<String>,
    pub role: TeamRole,
}

/// A vault that belongs to a team.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TeamVault {
    pub id: VaultId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    pub owner_id: UserId,
    pub encryption_mode: EncryptionMode,
    /// What the caller is in the vault. A manager of the team also sees vaults that they are not in.
    #[serde(default)]
    pub role: Option<Role>,
    /// How many people are in the vault. Nothing on a server that does not say it.
    #[serde(default)]
    pub member_count: Option<u32>,
    #[serde(default)]
    pub storage_used_bytes: u64,
    /// Who is in the vault, for a manager of the team who asked for it.
    #[serde(default)]
    pub members: Option<Vec<TeamVaultMember>>,
}

/// Someone who is in a vault of a team.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TeamVaultMember {
    pub user_id: UserId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub email: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub display_name: String,
    /// The path of the photo on the server.
    #[serde(default, rename = "avatar_url", deserialize_with = "path_on_server")]
    pub photo: Option<String>,
    pub role: Role,
    /// Whether the vault opens for them already.
    #[serde(default)]
    pub has_key: bool,
}

/// A vault that an invitation to a team opens too.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct InvitedVault {
    /// Nothing for someone who only has the link.
    #[serde(default, rename = "vault_id", deserialize_with = "optional")]
    pub id: Option<VaultId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub name: String,
    pub role: Role,
    #[serde(default)]
    pub encryption_mode: Option<EncryptionMode>,
}

/// An invitation to a team that nobody accepted yet.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TeamInvite {
    pub id: String,
    pub team_id: TeamId,
    #[serde(default, deserialize_with = "null_as_default")]
    pub team_name: String,
    #[serde(default, deserialize_with = "optional")]
    pub inviter_name: Option<String>,
    #[serde(rename = "invitee_email")]
    pub email: String,
    pub role: TeamRole,
    #[serde(default, deserialize_with = "null_as_default")]
    pub vaults: Vec<InvitedVault>,
    #[serde(default, deserialize_with = "optional")]
    pub expires_at: Option<String>,
    /// Lets whoever has it join. Only the answer to creating an invitation has it.
    #[serde(default, deserialize_with = "optional")]
    pub invite_url: Option<String>,
}

/// What an invitation link to a team shows to anyone who has it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TeamInvitePreview {
    pub team_name: String,
    #[serde(
        default,
        rename = "team_image_url",
        deserialize_with = "path_on_server"
    )]
    pub image: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub inviter_name: Option<String>,
    pub role: TeamRole,
    #[serde(default, deserialize_with = "null_as_default")]
    pub vaults: Vec<InvitedVault>,
    #[serde(default)]
    pub member_count: Option<u32>,
    #[serde(default, deserialize_with = "optional")]
    pub expires_at: Option<String>,
}

impl TeamInvitePreview {
    pub fn parse(json: &[u8]) -> Result<Self, WireError> {
        Ok(serde_json::from_slice(json)?)
    }
}

pub fn parse_team(json: &[u8]) -> Result<Team, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_teams(json: &[u8]) -> Result<Listing<Team>, WireError> {
    Ok(valid_items(parse_items(json, "teams")?, "id"))
}

pub fn parse_team_members(json: &[u8]) -> Result<Listing<TeamMember>, WireError> {
    Ok(valid_items(parse_items(json, "members")?, "user_id"))
}

pub fn parse_team_vaults(json: &[u8]) -> Result<Listing<TeamVault>, WireError> {
    Ok(valid_items(parse_items(json, "vaults")?, "id"))
}

pub fn parse_team_invite(json: &[u8]) -> Result<TeamInvite, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_team_invites(json: &[u8]) -> Result<Listing<TeamInvite>, WireError> {
    Ok(valid_items(parse_items(json, "invites")?, "id"))
}
