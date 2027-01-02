use language::tr;
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
};

use vault::VaultPath;

use crate::{Incoming, LeftOut, LeftOutReason};

/// A file of the other app as it is on the disk.
#[derive(Clone, Debug)]
pub struct TreeFile {
    pub path: VaultPath,
    pub location: PathBuf,
}

impl Incoming for TreeFile {
    fn path(&self) -> &VaultPath {
        &self.path
    }
}

/// The files and folders in a folder of the other app, in the order of their names. What is hidden is not
/// among them.
#[derive(Clone, Debug)]
pub struct Tree {
    pub location: PathBuf,
    pub files: Vec<TreeFile>,
    pub folders: Vec<VaultPath>,
    pub left_out: Vec<LeftOut>,
}

#[derive(Debug, thiserror::Error)]
pub enum TreeError {
    #[error("{}", tr!("the folder could not be read: {error}", error = .0))]
    Io(#[from] io::Error),
    #[error("{}", tr!("the folder is in this vault already"))]
    InsideVault,
    #[error("{}", tr!("the folder has this vault in it"))]
    AroundVault,
    #[error("{}", tr!("the folder has no notes in Markdown, which are files that end in .md"))]
    NoNotes,
}

impl Tree {
    pub fn read(location: &Path) -> Result<Self, TreeError> {
        let location = fs::canonicalize(location)?;
        let mut tree = Self {
            location: location.clone(),
            files: Vec::new(),
            folders: Vec::new(),
            left_out: Vec::new(),
        };
        let mut waiting = vec![(location, VaultPath::root())];
        while let Some((location, folder)) = waiting.pop() {
            let entries = match fs::read_dir(&location) {
                Ok(entries) => entries,
                Err(error) if folder.is_root() => return Err(error.into()),
                Err(error) => {
                    tree.leave_out(&location, LeftOutReason::Unreadable(error.to_string()));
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
                    tree.leave_out(&location, LeftOutReason::NotDownloaded);
                    continue;
                }
                let path = name.filter(|name| cfg!(windows) || !name.contains('\\'));
                let Some(path) = path.and_then(|name| folder.resolve(name).ok()) else {
                    tree.leave_out(&location, LeftOutReason::UnsupportedName);
                    continue;
                };
                if !path.is_followed() {
                    continue;
                }
                let kind = entry.file_type()?;
                if kind.is_symlink() {
                    tree.leave_out(&location, LeftOutReason::Symlink);
                } else if !kind.is_dir() && !kind.is_file() {
                    tree.leave_out(&location, LeftOutReason::SpecialFile);
                } else if !names.insert(path.clone()) {
                    tree.leave_out(&location, LeftOutReason::DuplicateName);
                } else if kind.is_dir() {
                    tree.folders.push(path.clone());
                    waiting.push((location, path));
                } else {
                    tree.files.push(TreeFile { path, location });
                }
            }
        }
        tree.folders.sort_unstable();
        tree.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
        Ok(tree)
    }

    /// Reads a folder to import into the vault at `vault`, which must be another place.
    pub fn read_for(location: &Path, vault: &Path) -> Result<Self, TreeError> {
        let (location, vault) = (fs::canonicalize(location)?, fs::canonicalize(vault)?);
        if location.starts_with(&vault) {
            return Err(TreeError::InsideVault);
        }
        if vault.starts_with(&location) {
            return Err(TreeError::AroundVault);
        }
        Self::read(&location)
    }

    /// Does the same for a folder that is of use only with notes in Markdown.
    pub fn read_notes_for(location: &Path, vault: &Path) -> Result<Self, TreeError> {
        let tree = Self::read_for(location, vault)?;
        match tree.files.iter().any(|file| file.path.is_markdown()) {
            true => Ok(tree),
            false => Err(TreeError::NoNotes),
        }
    }

    fn leave_out(&mut self, location: &Path, reason: LeftOutReason) {
        let path = location.strip_prefix(&self.location).unwrap_or(location);
        self.left_out.push(LeftOut {
            path: path.to_string_lossy().into_owned(),
            reason,
        });
    }

    /// What tells this folder from others, for [`Record::read`](crate::Record::read).
    pub fn id(&self) -> String {
        self.location.to_string_lossy().into_owned()
    }

    pub fn name(&self) -> String {
        let name = self.location.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

/// iCloud keeps `.Note.md.icloud` in place of a file that is not on the device.
fn is_placeholder(name: &str) -> bool {
    name.starts_with('.') && name.ends_with(".icloud")
}
