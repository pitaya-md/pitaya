use std::fmt;

use indexmap::IndexMap;
use properties::database::Preset;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use vault::{StatePath, VaultPath};

use crate::{
    Library, NewTemplate, Origin, Remote, Template, TemplateError, library::DEFAULT_FILE_NAME,
};

const SHARES: &str = "templates/shares.json";

/// What this vault shared as a template.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShareKey {
    /// The id of a note template.
    Note(String),
    /// The folder of a database.
    Database(VaultPath),
}

impl ShareKey {
    /// Reads a key of the file. Nothing for one that this version does not know.
    pub fn parse(key: &str) -> Option<Self> {
        match key.split_once(':')? {
            ("note", id) => Some(Self::Note(id.to_owned())),
            ("database", folder) => Some(Self::Database(VaultPath::parse(folder).ok()?)),
            _ => None,
        }
    }
}

/// Where the server keeps a template that this vault shared.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Share {
    pub share_id: String,
    pub audience: Audience,
    /// The only group that the server gives the template to.
    #[serde(default)]
    pub group_id: Option<String>,
    #[serde(default)]
    pub link: Option<String>,
}

/// Who can get a shared template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Audience {
    Team,
    Link,
    Market,
}

/// A note template of the team, which only the server and the memory of the app have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SharedTemplate {
    template: Template,
    body: String,
}

impl SharedTemplate {
    /// `updated_at` is when the server got this version.
    pub fn new(remote: Remote, updated_at: &str, new: NewTemplate) -> Self {
        let id = format!("team-{}", remote.id);
        let template = Template {
            body_path: format!("{id}.md"),
            id,
            name: new.name,
            description: Some(new.description).filter(|text| !text.is_empty()),
            target_folder_pattern: new.target_folder_pattern,
            file_name_pattern: new
                .file_name_pattern
                .unwrap_or_else(|| DEFAULT_FILE_NAME.to_owned()),
            custom_placeholders: new.custom_placeholders,
            ask_name: new.ask_name,
            source: Some(Origin::Team),
            remote: Some(remote),
            last_used_at: None,
            created_at: updated_at.to_owned(),
            updated_at: updated_at.to_owned(),
        };
        Self {
            template,
            body: new.body,
        }
    }

    pub fn template(&self) -> &Template {
        &self.template
    }

    pub fn body(&self) -> &str {
        &self.body
    }
}

/// A database template of the team, which only the server and the memory of the app have.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedDatabase {
    pub remote: Remote,
    pub preset: Preset,
}

impl fmt::Display for ShareKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Note(id) => write!(formatter, "note:{id}"),
            Self::Database(folder) => write!(formatter, "database:{folder}"),
        }
    }
}

type Shares = IndexMap<String, Value>;

impl Library {
    /// `None` when this vault does not share it, or no longer does.
    pub fn share(&self, key: &ShareKey) -> Result<Option<Share>, TemplateError> {
        Ok(self.shares()?.shift_remove(&key.to_string()))
    }

    /// Everything that this vault shares. Entries that this version does not know are left out, and
    /// stay in the file.
    pub fn shares(&self) -> Result<IndexMap<String, Share>, TemplateError> {
        let shares: Option<Shares> = self.vault().read_state(&StatePath::parse(SHARES)?)?;
        let shares = shares.unwrap_or_default().into_iter();
        Ok(shares
            .filter_map(|(key, share)| Some((key, serde_json::from_value(share).ok()?)))
            .collect())
    }

    pub fn remember_share(&self, key: &ShareKey, share: &Share) -> Result<(), TemplateError> {
        let value = serde_json::to_value(share)?;
        self.update_shares(|shares| {
            shares.insert(key.to_string(), value.clone());
        })
    }

    /// Forgets a share that ended. One that took its place meanwhile stays.
    pub fn forget_share(&self, key: &ShareKey, share_id: &str) -> Result<(), TemplateError> {
        let key = key.to_string();
        self.update_shares(|shares| {
            if shares
                .get(&key)
                .is_some_and(|share| share["shareId"] == share_id)
            {
                shares.shift_remove(&key);
            }
        })
    }

    /// Keeps the shares of databases whose folder has another name or place.
    pub fn move_shares(&self, from: &VaultPath, to: &VaultPath) -> Result<(), TemplateError> {
        let moved = |key: &str| {
            let rest = key.strip_prefix("database:")?.strip_prefix(from.as_str())?;
            let is_below = rest.is_empty() || rest.starts_with('/');
            is_below.then(|| format!("database:{to}{rest}"))
        };
        if !self.shares()?.keys().any(|key| moved(key).is_some()) {
            return Ok(());
        }
        self.update_shares(|shares| {
            let (leaving, staying): (Shares, Shares) = std::mem::take(shares)
                .into_iter()
                .partition(|(key, _)| moved(key).is_some());
            *shares = staying;
            shares.extend(
                leaving
                    .into_iter()
                    .filter_map(|(key, share)| Some((moved(&key)?, share))),
            );
        })
    }

    fn update_shares(&self, change: impl Fn(&mut Shares)) -> Result<(), TemplateError> {
        let path = StatePath::parse(SHARES)?;
        Ok(self.vault().update_state(&path, change)?)
    }
}
