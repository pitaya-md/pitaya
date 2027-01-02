use language::tr;
use std::fmt;

use jiff::Timestamp;
use plugin_manifest::Permission;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use vault::VaultPath;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Plugin,
    Theme,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Plugin, Self::Theme];

    /// The folder of the vault that has a folder for each of them.
    pub fn folder(self) -> VaultPath {
        let folder = match self {
            Self::Plugin => ".pitaya/plugins",
            Self::Theme => ".pitaya/themes",
        };
        VaultPath::parse(folder).unwrap_or_else(|error| unreachable!("{folder} is a path: {error}"))
    }
}

/// The id of a plugin or theme, which is safe as the name of a folder.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(Box<str>);

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("\"{id}\" is not a valid id", id = .0))]
pub struct InvalidEntryId(String);

impl EntryId {
    pub fn parse(id: &str) -> Result<Self, InvalidEntryId> {
        let is_allowed = |character: char| {
            character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
        };
        if id.is_empty() || id.starts_with('.') || id.ends_with('.') || !id.chars().all(is_allowed)
        {
            return Err(InvalidEntryId(id.to_owned()));
        }
        Ok(Self(id.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for EntryId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A repository on GitHub, as `owner/name`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository(Box<str>);

impl Repository {
    pub fn parse(address: &str) -> Option<Self> {
        let path = address
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("github.com/")
            .trim_end_matches('/')
            .trim_end_matches(".git");
        let (owner, name) = path.split_once('/')?;
        let is_name = |name: &str| {
            let is_allowed = |character: char| {
                character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
            };
            !matches!(name, "" | "." | "..") && name.chars().all(is_allowed)
        };
        (is_name(owner) && is_name(name)).then(|| Self(path.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn page(&self) -> String {
        format!("https://github.com/{self}")
    }
}

impl fmt::Display for Repository {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A plugin or theme of the marketplace, or one that is only in the vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub id: EntryId,
    pub name: String,
    pub author: String,
    pub description: String,
    /// `None` for one that the marketplace does not have.
    pub listing: Option<Listing>,
}

/// The version of an entry that the marketplace checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Listing {
    pub repository: Repository,
    pub version: String,
    pub(crate) tag: String,
    /// The version of Pitaya that it needs.
    pub requires: String,
    /// What a plugin asks for.
    pub permissions: Vec<Permission>,
    pub(crate) files: Vec<ReleaseFile>,
    pub published_at: Timestamp,
    pub downloads: u64,
    /// Whether the author still has the files that were checked.
    pub is_available: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct ReleaseFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Written {
    kind: Kind,
    id: String,
    name: String,
    author: String,
    description: String,
    repository: String,
    version: String,
    tag: String,
    requires: String,
    permissions: Vec<Permission>,
    files: Vec<ReleaseFile>,
    published_at: Timestamp,
    downloads: u64,
    available: bool,
}

impl Entry {
    /// One that is in the vault and that the marketplace may not have.
    pub fn installed(
        kind: Kind,
        id: EntryId,
        name: String,
        author: String,
        description: String,
    ) -> Self {
        Self {
            kind,
            id,
            name,
            author,
            description,
            listing: None,
        }
    }

    /// `None` when this version of the app cannot use it.
    pub(crate) fn read(value: &Value) -> Option<Self> {
        // The app takes templates from the server of the vault.
        if value.get("kind").and_then(Value::as_str) == Some("template") {
            return None;
        }
        let written = Written::deserialize(value)
            .inspect_err(|error| log::warn!("an item of the marketplace is not valid: {error}"))
            .ok()?;
        let id = EntryId::parse(&written.id)
            .inspect_err(|error| log::warn!("an item of the marketplace is left out: {error}"))
            .ok()?;
        let is_tag = |tag: &str| {
            let is_allowed = |letter: char| letter.is_ascii_alphanumeric() || letter == '.';
            !tag.starts_with('.') && !tag.is_empty() && tag.chars().all(is_allowed)
        };
        let listing = Listing {
            repository: Repository::parse(&written.repository)?,
            tag: is_tag(&written.tag).then_some(written.tag)?,
            version: written.version,
            requires: written.requires,
            permissions: written.permissions,
            files: written.files,
            published_at: written.published_at,
            downloads: written.downloads,
            is_available: written.available,
        };
        Some(Self {
            kind: written.kind,
            id,
            name: written.name,
            author: written.author,
            description: written.description,
            listing: Some(listing),
        })
    }

    /// Whether a search for `query` finds it.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        let repository = self.listing.as_ref();
        let texts = [
            self.name.as_str(),
            &self.author,
            &self.description,
            repository.map_or("", |listing| listing.repository.as_str()),
        ];
        let mut texts = texts.into_iter();
        texts.any(|text| text.to_lowercase().contains(&query))
    }
}
