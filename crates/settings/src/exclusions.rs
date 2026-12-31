use std::sync::Arc;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use vault::{Entry, Snapshot, VaultPath};

/// The files that `files.excludePatterns` keeps out of lists. The patterns are those of a
/// `.gitignore` in the folder of the vault.
#[derive(Clone, Debug)]
pub struct Exclusions(Arc<Gitignore>);

impl Exclusions {
    /// `None` when one of the patterns is not a pattern.
    pub fn new(patterns: &[impl AsRef<str>]) -> Option<Self> {
        let mut builder = GitignoreBuilder::new("");
        for pattern in patterns {
            builder.add_line(None, pattern.as_ref()).ok()?;
        }
        Some(Self(Arc::new(builder.build().ok()?)))
    }

    /// Leaves out the patterns that are none.
    pub fn from_valid(patterns: &[Arc<str>]) -> Self {
        let is_valid = |pattern: &&Arc<str>| {
            let is_valid = Self::new(&[pattern]).is_some();
            if !is_valid {
                log::warn!("“{pattern}” excludes nothing, because it is not a pattern");
            }
            is_valid
        };
        let valid: Vec<_> = patterns.iter().filter(is_valid).collect();
        Self::new(&valid).unwrap_or_default()
    }

    /// Whether a pattern names this entry. What is in an excluded folder is excluded with it.
    pub fn has(&self, entry: &Entry) -> bool {
        let path = entry.path().as_str();
        self.0.matched(path, entry.is_folder()).is_ignore()
    }

    /// The entries of the vault without the excluded ones.
    pub fn visible<'a>(&'a self, files: &'a Snapshot) -> impl Iterator<Item = &'a Entry> {
        let mut folders = vec![files.root().children().iter()];
        std::iter::from_fn(move || {
            loop {
                let Some(entry) = folders.last_mut()?.next() else {
                    folders.pop();
                    continue;
                };
                if self.has(entry) {
                    continue;
                }
                folders.push(entry.children().iter());
                return Some(entry);
            }
        })
    }

    /// Whether the file is excluded, or in a folder that is.
    pub fn covers(&self, path: &VaultPath) -> bool {
        let matched = self.0.matched_path_or_any_parents(path.as_str(), false);
        matched.is_ignore()
    }
}

impl Default for Exclusions {
    fn default() -> Self {
        Self(Arc::new(Gitignore::empty()))
    }
}
