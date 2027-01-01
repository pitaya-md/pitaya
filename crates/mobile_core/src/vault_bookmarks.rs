use notes_index::{Bookmarks, BookmarksError};
use serde::Serialize;
use serde_json::Number;
use vault::VaultPath;

use crate::{
    CoreError, OpenVault,
    error::{failed, json},
};

#[derive(Serialize)]
struct Item<'a> {
    path: &'a str,
    #[serde(rename = "addedAt")]
    added_at: &'a Number,
}

fn listed(bookmarks: Result<Bookmarks, BookmarksError>) -> Result<String, CoreError> {
    let bookmarks = bookmarks.map_err(failed)?;
    let items = bookmarks.items().iter().map(|item| Item {
        path: item.path.as_str(),
        added_at: &item.added_at,
    });
    json(&items.collect::<Vec<_>>())
}

/// Every function returns the whole list, as JSON.
#[uniffi::export]
impl OpenVault {
    pub fn bookmarks(&self) -> Result<String, CoreError> {
        listed(Bookmarks::read(&self.vault))
    }

    pub fn set_bookmark(&self, path: &str, is_bookmarked: bool) -> Result<String, CoreError> {
        let path = VaultPath::parse(path)?;
        listed(Bookmarks::set(&self.vault, &path, is_bookmarked))
    }

    /// The bookmark of `from` shows `to` and keeps its place.
    pub fn move_bookmark(&self, from: &str, to: &str) -> Result<String, CoreError> {
        let (from, to) = (VaultPath::parse(from)?, VaultPath::parse(to)?);
        listed(Bookmarks::rename(&self.vault, &from, &to))
    }

    pub fn reorder_bookmark(&self, path: &str, index: u32) -> Result<String, CoreError> {
        let path = VaultPath::parse(path)?;
        listed(Bookmarks::reorder(&self.vault, &path, index as usize))
    }
}
