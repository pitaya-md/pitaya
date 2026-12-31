use std::fmt;

use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;
use url::Url;
use vault::VaultPath;

const MAX_SCREENSHOTS: usize = 6;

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
#[error("\"{0}\" is not a valid id")]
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

/// A plugin or theme of the registry, or one that is only in the vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub id: EntryId,
    pub name: String,
    pub author: String,
    pub author_url: Option<Url>,
    pub description: String,
    pub cover: Option<Url>,
    pub screenshots: Vec<Url>,
    /// `None` for one that the registry does not have.
    pub repository: Option<Repository>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Written {
    id: String,
    name: String,
    repo: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    author_url: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    cover_image_url: String,
    #[serde(default)]
    screenshots: Vec<Value>,
}

impl Entry {
    /// One that is installed and that the registry may not have.
    pub fn installed(kind: Kind, id: EntryId, name: String, author: String) -> Self {
        Self {
            kind,
            id,
            name,
            author,
            author_url: None,
            description: String::new(),
            cover: None,
            screenshots: Vec::new(),
            repository: None,
        }
    }

    /// `None` when something is missing that it cannot do without.
    pub(crate) fn read(kind: Kind, value: &Value) -> Option<Self> {
        let written = Written::deserialize(value)
            .inspect_err(|error| log::warn!("an entry of the registry is not valid: {error}"))
            .ok()?;
        let id = EntryId::parse(&written.id)
            .inspect_err(|error| log::warn!("an entry of the registry is left out: {error}"))
            .ok()?;
        let mut screenshots = Vec::new();
        for address in written.screenshots.iter().filter_map(Value::as_str) {
            screenshots.extend(web_address(address).filter(|url| !screenshots.contains(url)));
        }
        screenshots.truncate(MAX_SCREENSHOTS);
        Some(Self {
            kind,
            id,
            name: written.name,
            author: written.author,
            author_url: web_address(&written.author_url),
            description: written.description,
            cover: web_address(&written.cover_image_url),
            screenshots,
            repository: Some(Repository::parse(&written.repo)?),
        })
    }

    /// Whether a search for `query` finds it.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        let texts = [
            self.name.as_str(),
            &self.author,
            &self.description,
            self.repository.as_ref().map_or("", Repository::as_str),
        ];
        let mut texts = texts.into_iter();
        texts.any(|text| text.to_lowercase().contains(&query))
    }
}

fn web_address(address: &str) -> Option<Url> {
    let url = Url::parse(address.trim()).ok()?;
    (url.scheme() == "https").then_some(url)
}
