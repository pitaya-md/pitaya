use language::tr;
use std::{
    ffi::OsString,
    fs, io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use ignore::WalkBuilder;
use rustc_hash::FxHashMap;
use settings::FilesSettings;
use thiserror::Error;
use vault::{PathError, VaultPath};

/// A person can choose the folder of a whole disk, and then nobody waits for the exact number.
const MOST_FILES: usize = 100_000;

/// What is in a folder that may become a vault.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Contents {
    /// What is directly in it, folders first.
    pub items: Vec<Item>,
    pub notes: usize,
    /// There are more files than were looked at.
    pub is_partial: bool,
    pub is_empty: bool,
    pub is_vault: bool,
    pub is_obsidian: bool,
}

/// A file or a folder that is directly in the vault to be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub name: String,
    pub is_folder: bool,
    pub notes: usize,
}

impl Item {
    /// The pattern of the excluded files that names only this.
    pub(crate) fn pattern(&self) -> Arc<str> {
        let mut pattern = String::from("/");
        for letter in self.name.chars() {
            match letter {
                // The settings show the patterns with commas between them.
                ',' => pattern.push('?'),
                '*' | '?' | '[' | ']' | '\\' | ' ' => pattern.extend(['\\', letter]),
                letter => pattern.push(letter),
            }
        }
        pattern.into()
    }
}

impl Contents {
    /// Blocks, so call it from a background task. Folders that cannot be read are left out.
    pub(crate) fn read(folder: &Path) -> Self {
        let files = WalkBuilder::new(folder)
            .standard_filters(false)
            .hidden(true)
            .build();
        let mut files = files.filter_map(Result::ok);
        let is_note = |path: &Path| {
            let extension = path.extension();
            extension.is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
        };
        let mut items: FxHashMap<OsString, (bool, usize)> = FxHashMap::default();
        for file in files.by_ref().take(MOST_FILES) {
            let Some(Component::Normal(name)) = file
                .path()
                .strip_prefix(folder)
                .ok()
                .and_then(|path| path.components().next())
            else {
                continue;
            };
            let is_file = file.file_type().is_some_and(|kind| kind.is_file());
            let item = items.entry(name.to_owned()).or_default();
            item.0 |= file.depth() == 1 && file.file_type().is_some_and(|kind| kind.is_dir());
            item.1 += usize::from(is_file && is_note(file.path()));
        }
        let usual = FilesSettings::default().exclude_patterns;
        let items = items.into_iter().filter_map(|(name, (is_folder, notes))| {
            Some(Item {
                name: name.into_string().ok()?,
                is_folder,
                notes,
            })
        });
        let mut items: Vec<_> = items
            .filter(|item| !usual.iter().any(|pattern| **pattern == *item.name))
            .collect();
        items.sort_by_cached_key(|item| (!item.is_folder, item.name.to_lowercase()));
        Self {
            notes: items.iter().map(|item| item.notes).sum(),
            items,
            is_partial: files.next().is_some(),
            is_empty: is_empty(folder).unwrap_or_default(),
            is_vault: is_vault(folder),
            is_obsidian: folder.join(".obsidian").is_dir(),
        }
    }
}

/// The Finder leaves a file of its own in every folder that it showed.
fn is_empty(folder: &Path) -> io::Result<bool> {
    for entry in fs::read_dir(folder)? {
        if entry?.file_name() != ".DS_Store" {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_vault(folder: &Path) -> bool {
    folder.join(".pitaya/vault.json").is_file()
}

#[derive(Debug, Error)]
pub enum CreateError {
    #[error("{}", tr!("Give the vault a name"))]
    NoName,
    #[error("{}", tr!("The name cannot be used: {error}", error = .0))]
    Name(PathError),
    #[error("{}", tr!("The name cannot contain a slash or start with a dot"))]
    Hidden,
    #[error("{}", tr!("“{folder}” has files in it already. Choose another name, or open it as a \
                       folder", folder = .0))]
    Taken(String),
    #[error("{}", tr!("The folder cannot be made: {error}", error = .0))]
    Io(#[from] io::Error),
}

/// Where a vault with this name goes.
pub fn place(parent: &Path, name: &str) -> Result<PathBuf, CreateError> {
    let path = VaultPath::parse(name.trim()).map_err(|error| match error {
        PathError::Empty => CreateError::NoName,
        error => CreateError::Name(error),
    })?;
    if name.contains('/') || !path.is_followed() {
        return Err(CreateError::Hidden);
    }
    Ok(parent.join(path.as_str()))
}

/// Makes the folder. One that is there and empty is fine.
pub fn create(folder: &Path) -> Result<(), CreateError> {
    fs::create_dir_all(folder)?;
    if !is_empty(folder)? {
        let name = folder.file_name().unwrap_or_default();
        return Err(CreateError::Taken(name.to_string_lossy().into_owned()));
    }
    Ok(())
}
