//! The texts from which merges start. The server keeps only the latest versions of a file, so it can
//! have lost the one that a change here began with, after a time without a connection.

use merge::is_mergeable;
use sync::{ContentHash, SyncPath};

use crate::{Engine, error::Result};

/// A longer text is not kept, so its merge needs the server to still have that version.
const LONGEST: usize = 1 << 20;

impl Engine {
    /// Keeps the text that a file had when this device and the server last agreed, because the file
    /// has a change that was not sent yet.
    pub(crate) fn keep_start(
        &mut self,
        path: &SyncPath,
        content: ContentHash,
        text: &[u8],
    ) -> Result<()> {
        if !is_mergeable(path.as_str()) || text.len() > LONGEST {
            return Ok(());
        }
        self.seal_start(content, text)
    }

    pub(crate) fn seal_start(&mut self, content: ContentHash, text: &[u8]) -> Result<()> {
        if self.store.has_start(content) {
            return Ok(());
        }
        let sealed = self.files.seal(text)?;
        self.store.keep_start(content, &sealed)
    }

    /// Forgets the texts from which no merge can start any more. Files can share a text, so it stays
    /// while one of them waits. The `settled` one no longer does.
    pub(crate) fn release_starts(&mut self, settled: Option<&SyncPath>) -> Result<()> {
        let is_over = |path: &&SyncPath| Some(*path) == settled || self.store.file(path).is_none();
        let shared = self.store.shared_texts().keys();
        for path in shared.filter(is_over).cloned().collect::<Vec<_>>() {
            self.store.forget_shared(&path)?;
        }
        if self.store.starts().is_empty() {
            return Ok(());
        }
        let mut unneeded = self.store.starts().clone();
        for content in self.store.shared_texts().values() {
            unneeded.remove(content);
        }
        for (path, record) in self.store.files() {
            if let Some(ancestor) = record.ancestor
                && unneeded.contains(&ancestor)
                && settled != Some(path)
                && (record.conflict.is_some()
                    || self.store.todos().contains_key(path)
                    || self.live.contains_key(path))
            {
                unneeded.remove(&ancestor);
            }
        }
        unneeded
            .into_iter()
            .try_for_each(|content| self.store.forget_start(content))
    }

    pub(crate) fn start(&self, content: ContentHash) -> Option<Vec<u8>> {
        let sealed = self.store.start(content)?;
        self.files
            .open(&sealed)
            .inspect_err(|error| log::warn!("a merge does without the text kept here: {error}"))
            .ok()
            .filter(|text| ContentHash::of(text) == content)
    }
}
