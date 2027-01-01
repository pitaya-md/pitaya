use base64ct::{Base64, Encoding};
use serde::{Deserialize, Serialize};

use super::{Listing, WireError, null_as_default, optional, parse_items, sharing::valid_items};
use crate::{EncodingError, UserId};

/// A template that someone shared, without its content. The server reads all of this.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct TemplateShare {
    pub id: String,
    pub kind: TemplateKind,
    pub audience: TemplateAudience,
    /// The only group that the server gives it to.
    #[serde(default, deserialize_with = "optional")]
    pub group_id: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub group_name: Option<String>,
    /// Missing when the account of the owner is gone.
    #[serde(default, deserialize_with = "optional")]
    pub owner_id: Option<UserId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub owner_name: String,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub description: String,
    /// Goes up with every new content.
    pub version: u64,
    pub status: TemplateStatus,
    /// Why the server does not list it in the marketplace.
    #[serde(default, deserialize_with = "null_as_default")]
    pub review_note: String,
    /// What the link of a public template has.
    #[serde(default, deserialize_with = "null_as_default")]
    pub slug: String,
    /// Whether it has example notes.
    #[serde(
        default,
        rename = "include_samples",
        deserialize_with = "null_as_default"
    )]
    pub includes_samples: bool,
    pub updated_at: String,
}

impl TemplateShare {
    /// Whether people outside of the vault can get it, or will after the server checked it.
    pub fn is_public(&self) -> bool {
        self.audience != TemplateAudience::Team
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateKind {
    Note,
    Database,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateAudience {
    /// The members of the vault.
    Team,
    /// Everyone with the link.
    Link,
    Market,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TemplateStatus {
    PendingReview,
    Published,
    Rejected,
}

/// The content of a shared template as the server keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplatePayload {
    pub content: Vec<u8>,
    pub is_encrypted: bool,
}

/// A template that everyone can use, as strangers see it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct PublicTemplate {
    /// What its link has.
    pub slug: String,
    pub kind: TemplateKind,
    pub name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub description: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub owner_name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub file_count: u64,
    pub version: u64,
    pub updated_at: String,
}

pub fn parse_template_share(json: &[u8]) -> Result<TemplateShare, WireError> {
    Ok(serde_json::from_slice(json)?)
}

pub fn parse_template_shares(json: &[u8]) -> Result<Listing<TemplateShare>, WireError> {
    Ok(valid_items(parse_items(json, "templates")?, "id"))
}

pub fn parse_template_payload(json: &[u8]) -> Result<TemplatePayload, WireError> {
    #[derive(Deserialize)]
    struct Raw {
        payload: String,
        encrypted: bool,
    }
    let raw: Raw = serde_json::from_slice(json)?;
    Ok(TemplatePayload {
        content: Base64::decode_vec(&raw.payload).map_err(|_| EncodingError::Base64)?,
        is_encrypted: raw.encrypted,
    })
}

pub fn parse_public_templates(json: &[u8]) -> Result<Listing<PublicTemplate>, WireError> {
    Ok(valid_items(parse_items(json, "templates")?, "slug"))
}

/// Reads a public template and its content, which is not encrypted.
pub fn parse_public_template(json: &[u8]) -> Result<(PublicTemplate, Vec<u8>), WireError> {
    #[derive(Deserialize)]
    struct Raw {
        template: PublicTemplate,
        payload: String,
    }
    let raw: Raw = serde_json::from_slice(json)?;
    let content = Base64::decode_vec(&raw.payload).map_err(|_| EncodingError::Base64)?;
    Ok((raw.template, content))
}
