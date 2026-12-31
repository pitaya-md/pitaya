use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::{Path, PathBuf},
};

use vault::VaultPath;

use crate::{ObsidianPlugin, ObsidianTheme, config::Config};

const CONFIG_FOLDER: &str = ".obsidian";

/// An Obsidian vault, or any folder with notes.
#[derive(Clone, Debug)]
pub struct Source {
    location: PathBuf,
    has_config: bool,
    pub(crate) config: Config,
    pub(crate) files: Vec<SourceFile>,
    pub(crate) folders: Vec<VaultPath>,
    pub(crate) left_out: Vec<LeftOut>,
    /// The files by their paths in lower case, because links of Obsidian ignore case.
    by_key: HashMap<String, VaultPath>,
}

#[derive(Clone, Debug)]
pub(crate) struct SourceFile {
    pub path: VaultPath,
    pub location: PathBuf,
}

/// Something that did not come along.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    /// The path from the folder of the other vault.
    pub path: String,
    pub reason: LeftOutReason,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LeftOutReason {
    #[error("it is a link to another place")]
    Symlink,
    #[error("its name is not supported")]
    UnsupportedName,
    #[error("another file has the same name")]
    DuplicateName,
    #[error("it is not a file")]
    SpecialFile,
    #[error("it is in iCloud and not on this device")]
    NotDownloaded,
    #[error("it could not be read: {0}")]
    Unreadable(String),
}

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("the folder could not be read: {0}")]
    Io(#[from] io::Error),
    #[error("the folder is in this vault already")]
    InsideVault,
    #[error("the folder has this vault in it")]
    AroundVault,
}

impl Source {
    /// Reads the file tree and the settings of the vault at `location`.
    pub fn read(location: &Path) -> Result<Self, SourceError> {
        let location = fs::canonicalize(location)?;
        let config = location.join(CONFIG_FOLDER);
        let mut source = Self {
            has_config: config.is_dir(),
            config: Config::read(&config),
            files: Vec::new(),
            folders: Vec::new(),
            left_out: Vec::new(),
            by_key: HashMap::new(),
            location: location.clone(),
        };
        let mut waiting = vec![(location, VaultPath::root())];
        while let Some((location, folder)) = waiting.pop() {
            let entries = match fs::read_dir(&location) {
                Ok(entries) => entries,
                Err(error) if folder.is_root() => return Err(error.into()),
                Err(error) => {
                    source.leave_out(&location, LeftOutReason::Unreadable(error.to_string()));
                    continue;
                }
            };
            let mut names = HashSet::new();
            for entry in entries {
                let entry = entry?;
                let location = entry.path();
                let file_name = entry.file_name();
                let name = file_name.to_str();
                if name.is_some_and(is_placeholder) {
                    source.leave_out(&location, LeftOutReason::NotDownloaded);
                    continue;
                }
                let path = name.filter(|name| cfg!(windows) || !name.contains('\\'));
                let Some(path) = path.and_then(|name| folder.resolve(name).ok()) else {
                    source.leave_out(&location, LeftOutReason::UnsupportedName);
                    continue;
                };
                if !path.is_followed() {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_symlink() {
                    source.leave_out(&location, LeftOutReason::Symlink);
                } else if !kind.is_dir() && !kind.is_file() {
                    source.leave_out(&location, LeftOutReason::SpecialFile);
                } else if !names.insert(path.clone()) {
                    source.leave_out(&location, LeftOutReason::DuplicateName);
                } else if kind.is_dir() {
                    source.folders.push(path.clone());
                    waiting.push((location, path));
                } else {
                    source
                        .by_key
                        .insert(path.as_str().to_lowercase(), path.clone());
                    source.files.push(SourceFile { path, location });
                }
            }
        }
        source.folders.sort_unstable();
        source.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(source)
    }

    /// Reads a vault to import into the one at `vault`, which must be another place.
    pub fn read_for(location: &Path, vault: &Path) -> Result<Self, SourceError> {
        let (location, vault) = (fs::canonicalize(location)?, fs::canonicalize(vault)?);
        if location.starts_with(&vault) {
            return Err(SourceError::InsideVault);
        }
        if vault.starts_with(&location) {
            return Err(SourceError::AroundVault);
        }
        Self::read(&location)
    }

    fn leave_out(&mut self, location: &Path, reason: LeftOutReason) {
        let path = location.strip_prefix(&self.location).unwrap_or(location);
        self.left_out.push(LeftOut {
            path: path.to_string_lossy().into_owned(),
            reason,
        });
    }

    /// Whether Obsidian ever opened the folder.
    pub fn has_config(&self) -> bool {
        self.has_config
    }

    /// The themes that are installed in Obsidian, whether one is in use or not.
    pub fn themes(&self) -> Vec<ObsidianTheme> {
        let config = self.location.join(CONFIG_FOLDER);
        ObsidianTheme::all_in(&config, &self.config.community_plugins)
    }

    /// The plugins that are installed in Obsidian, turned on or not.
    pub fn plugins(&self) -> Vec<ObsidianPlugin> {
        let config = self.location.join(CONFIG_FOLDER);
        ObsidianPlugin::all_in(&config, &self.config.community_plugins)
    }

    pub fn name(&self) -> String {
        let name = self.location.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    pub fn note_count(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.path.is_markdown())
            .count()
    }

    pub fn attachment_count(&self) -> usize {
        self.files.len() - self.note_count()
    }

    pub(crate) fn find(&self, path: &str) -> Option<&VaultPath> {
        let path = path.trim_matches('/').to_lowercase();
        self.by_key.get(&path)
    }

    pub(crate) fn location_of(&self, path: &VaultPath) -> Option<&Path> {
        let place = self
            .files
            .binary_search_by(|file| file.path.cmp(path))
            .ok()?;
        Some(&self.files[place].location)
    }
}

/// iCloud keeps `.Note.md.icloud` in place of a file that is not on the device.
fn is_placeholder(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".icloud")
}
