use std::{collections::BTreeSet, time::SystemTime};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use vault::{StatePath, StatePathError, Vault, VaultPath};

use crate::update::moved;

const FILE: &str = "bookmarks.json";
const VERSION: u32 = 1;

/// The bookmarked notes in the order that the user gave them, from `.pitaya/bookmarks.json`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Bookmarks {
    version: u32,
    items: Vec<Bookmark>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub path: VaultPath,
    /// Milliseconds since 1970.
    pub added_at: serde_json::Number,
}

#[derive(Debug, thiserror::Error)]
pub enum BookmarksError {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    StatePath(#[from] StatePathError),
}

impl Default for Bookmarks {
    fn default() -> Self {
        Self {
            version: VERSION,
            items: Vec::new(),
        }
    }
}

impl<'de> Deserialize<'de> for Bookmarks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::from_json(&Value::deserialize(deserializer)?, now()))
    }
}

/// The TypeScript apps refuse a path with `..`, wherever it leads.
fn note_path(raw: &str) -> Option<VaultPath> {
    let raw = raw.trim().replace('\\', "/");
    if raw
        .split('/')
        .skip(1)
        .any(|part| matches!(part, "." | ".."))
    {
        return None;
    }
    let path = VaultPath::parse(&raw).ok()?;
    is_note(&path).then_some(path)
}

fn is_note(path: &VaultPath) -> bool {
    path.is_markdown() && !path.is_config()
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    now.map_or(0, |now| now.as_millis() as u64)
}

impl Bookmarks {
    /// Older versions wrote a list of paths. Entries that are not a note of the vault are left out,
    /// and those without a time get the time `now`, a millisecond apart.
    pub(crate) fn from_json(document: &Value, now: u64) -> Self {
        let (items, is_list) = match document {
            Value::Array(items) => (Some(items), true),
            document => (document.get("items").and_then(Value::as_array), false),
        };
        let mut bookmarks = Self::default();
        for (index, item) in items.into_iter().flatten().enumerate() {
            let path = item.as_str().or_else(|| item.get("path")?.as_str());
            let Some(path) = path.and_then(note_path) else {
                continue;
            };
            if bookmarks.contains(&path) {
                continue;
            }
            let place = if is_list {
                index
            } else {
                bookmarks.items.len()
            };
            let added_at = item.get("addedAt").and_then(Value::as_number).cloned();
            bookmarks.items.push(Bookmark {
                path,
                added_at: added_at.unwrap_or_else(|| (now + place as u64).into()),
            });
        }
        bookmarks
    }

    pub fn read(vault: &Vault) -> Result<Self, BookmarksError> {
        let bookmarks = vault.read_state(&StatePath::parse(FILE)?)?;
        Ok(bookmarks.unwrap_or_default())
    }

    fn update(vault: &Vault, change: impl Fn(&mut Self)) -> Result<Self, BookmarksError> {
        let updated = vault.update_state(&StatePath::parse(FILE)?, |bookmarks: &mut Self| {
            change(bookmarks);
            bookmarks.clone()
        });
        Ok(updated?)
    }

    pub fn items(&self) -> &[Bookmark] {
        &self.items
    }

    pub fn contains(&self, path: &VaultPath) -> bool {
        self.items.iter().any(|item| item.path == *path)
    }

    /// Adds a note at the end, or takes it out. Only notes can have a bookmark. Returns the
    /// bookmarks as they are now, as every change does.
    pub fn set(
        vault: &Vault,
        path: &VaultPath,
        is_bookmarked: bool,
    ) -> Result<Self, BookmarksError> {
        Self::update(vault, |bookmarks| {
            if !is_bookmarked {
                bookmarks.items.retain(|item| item.path != *path);
            } else if is_note(path) && !bookmarks.contains(path) {
                bookmarks.items.push(Bookmark {
                    path: path.clone(),
                    added_at: now().into(),
                });
            }
        })
    }

    /// Moves a bookmark so that `index` is its new place.
    pub fn reorder(vault: &Vault, path: &VaultPath, index: usize) -> Result<Self, BookmarksError> {
        Self::update(vault, |bookmarks| {
            let items = &mut bookmarks.items;
            if let Some(old) = items.iter().position(|item| item.path == *path) {
                let bookmark = items.remove(old);
                items.insert(index.min(items.len()), bookmark);
            }
        })
    }

    /// Follows a note or a folder to its new path. A [`RenamePlan`](crate::RenamePlan) does this
    /// already.
    pub fn rename(vault: &Vault, from: &VaultPath, to: &VaultPath) -> Result<Self, BookmarksError> {
        let current = Self::read(vault)?;
        if !current.items.iter().any(|item| item.path.is_within(from)) {
            return Ok(current);
        }
        Self::update(vault, |bookmarks| {
            let mut seen = BTreeSet::new();
            bookmarks.items.retain_mut(|item| {
                if let Some(path) = moved(&item.path, from, to) {
                    item.path = path;
                }
                is_note(&item.path) && seen.insert(item.path.clone())
            });
        })
    }

    /// Takes out a deleted note, or every note in a deleted folder.
    pub fn remove_within(vault: &Vault, path: &VaultPath) -> Result<Self, BookmarksError> {
        Self::update(vault, |bookmarks| {
            bookmarks.items.retain(|item| !item.path.is_within(path));
        })
    }
}
