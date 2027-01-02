use std::{collections::HashMap, path::Path};

use import::{Tree, TreeError};
use vault::VaultPath;

use crate::{ObsidianPlugin, ObsidianTheme, config::Config};

const CONFIG_FOLDER: &str = ".obsidian";

/// An Obsidian vault, or any folder with notes.
#[derive(Clone, Debug)]
pub struct Source {
    pub(crate) tree: Tree,
    has_config: bool,
    pub(crate) config: Config,
    /// The files by their paths in lower case, because links of Obsidian ignore case.
    by_key: HashMap<String, VaultPath>,
}

impl Source {
    /// Reads the file tree and the settings of the vault at `location`.
    pub fn read(location: &Path) -> Result<Self, TreeError> {
        Ok(Self::of(Tree::read(location)?))
    }

    /// Reads a vault to import into the one at `vault`, which must be another place.
    pub fn read_for(location: &Path, vault: &Path) -> Result<Self, TreeError> {
        Ok(Self::of(Tree::read_for(location, vault)?))
    }

    fn of(tree: Tree) -> Self {
        let config = tree.location.join(CONFIG_FOLDER);
        let paths = tree.files.iter().map(|file| &file.path);
        let by_key = paths.map(|path| (path.as_str().to_lowercase(), path.clone()));
        Self {
            has_config: config.is_dir(),
            config: Config::read(&config),
            by_key: by_key.collect(),
            tree,
        }
    }

    /// Whether Obsidian ever opened the folder.
    pub fn has_config(&self) -> bool {
        self.has_config
    }

    /// The themes that are installed in Obsidian, whether one is in use or not.
    pub fn themes(&self) -> Vec<ObsidianTheme> {
        let config = self.tree.location.join(CONFIG_FOLDER);
        ObsidianTheme::all_in(&config, &self.config.community_plugins)
    }

    /// The plugins that are installed in Obsidian, turned on or not.
    pub fn plugins(&self) -> Vec<ObsidianPlugin> {
        let config = self.tree.location.join(CONFIG_FOLDER);
        ObsidianPlugin::all_in(&config, &self.config.community_plugins)
    }

    /// What tells this vault from others, for [`import::Record::read`].
    pub fn id(&self) -> String {
        self.tree.id()
    }

    pub fn name(&self) -> String {
        self.tree.name()
    }

    pub fn note_count(&self) -> usize {
        let files = self.tree.files.iter();
        files.filter(|file| file.path.is_markdown()).count()
    }

    pub fn attachment_count(&self) -> usize {
        self.tree.files.len() - self.note_count()
    }

    pub(crate) fn find(&self, path: &str) -> Option<&VaultPath> {
        let path = path.trim_matches('/').to_lowercase();
        self.by_key.get(&path)
    }

    pub(crate) fn location_of(&self, path: &VaultPath) -> Option<&Path> {
        let place = self
            .tree
            .files
            .binary_search_by(|file| file.path.cmp(path))
            .ok()?;
        Some(&self.tree.files[place].location)
    }
}
