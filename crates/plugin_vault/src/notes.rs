//! What plugins learn about the notes of a vault: their metadata, links, tags and bookmarks.

use std::{collections::BTreeMap, sync::Arc};

use notes_index::{Bookmarks, Snapshot};
use parking_lot::RwLock;
use plugin_host::{Bookmark, FileMetadata, HostError, HostResult, Links, VaultPath};

use crate::files::{Files, plugin_path};

pub struct Notes {
    files: Arc<Files>,
    /// The one place where plugins learn about links and tags.
    index: RwLock<Option<Snapshot>>,
}

impl Notes {
    pub fn new(files: Arc<Files>) -> Self {
        Self {
            files,
            index: RwLock::default(),
        }
    }

    pub fn set_index(&self, index: Snapshot) {
        *self.index.write() = Some(index);
    }

    fn index(&self) -> HostResult<Snapshot> {
        let index = self.index.read().clone();
        index.ok_or(HostError::Unsupported("links before the vault is read"))
    }

    pub fn metadata(&self, path: &VaultPath) -> HostResult<Option<FileMetadata>> {
        let text = self.files.text(path)?;
        Ok(text.map(|text| plugin_notes::metadata(&text)))
    }

    pub fn links(&self) -> HostResult<Links> {
        let mut links = Links::default();
        let index = self.index.read().clone();
        for (path, note) in index.iter().flat_map(Snapshot::notes) {
            let Some(source) = plugin_path(path) else {
                continue;
            };
            let mut resolved = BTreeMap::new();
            let mut unresolved = BTreeMap::new();
            for link in note.links() {
                let target = index.as_ref().and_then(|index| index.follow(&link, path));
                let count: &mut u32 = match target {
                    Some(target) => resolved.entry(target.to_string()).or_default(),
                    None if link.target.contains("://") => continue,
                    None => unresolved.entry(link.target.to_owned()).or_default(),
                };
                *count += 1;
            }
            links.resolved.insert(source.clone(), resolved);
            links.unresolved.insert(source, unresolved);
        }
        Ok(links)
    }

    pub fn link_target(&self, link: &str, source: &VaultPath) -> HostResult<Option<VaultPath>> {
        let index = self.index()?;
        let source = self.files.locate(source)?;
        let target = index.follow_wiki_link(link, &source);
        Ok(target.and_then(plugin_path))
    }

    pub fn link_text(&self, path: &VaultPath) -> HostResult<Option<String>> {
        let path = self.files.locate(path)?;
        Ok(self.index()?.link_text(&path))
    }

    pub fn tags(&self) -> HostResult<BTreeMap<String, u32>> {
        let index = self.index.read();
        let tags = index.iter().flat_map(Snapshot::tags);
        Ok(tags
            .map(|(tag, count)| {
                let count = u32::try_from(count).unwrap_or(u32::MAX);
                (format!("#{}", tag.trim_start_matches('#')), count)
            })
            .collect())
    }

    pub fn bookmarks(&self) -> HostResult<Vec<Bookmark>> {
        let bookmarks = Bookmarks::read(self.files.vault());
        let bookmarks = bookmarks.map_err(|error| HostError::Failed(error.to_string()))?;
        Ok(plugin_bookmarks(&bookmarks))
    }
}

pub fn plugin_bookmarks(bookmarks: &Bookmarks) -> Vec<Bookmark> {
    let bookmarks = bookmarks.items().iter().filter_map(|bookmark| {
        let added_at = bookmark.added_at.as_f64().unwrap_or_default();
        Some(Bookmark {
            path: plugin_path(&bookmark.path)?,
            added_at: added_at as u64,
        })
    });
    bookmarks.collect()
}
