use std::{
    io,
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::{note::Revision, path::VaultPath};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{} is not a folder", .0.display())]
    NotAFolder(PathBuf),
    #[error("{} is already open in another window or process", .0.display())]
    AlreadyOpen(PathBuf),
    /// The vault was moved, deleted or unmounted after it was opened. Nothing was written.
    #[error("the vault folder {} is gone", .0.display())]
    RootLost(PathBuf),
    #[error("some folders of the vault {} could not be read", .0.display())]
    Incomplete(PathBuf),
    #[error("the vault was closed")]
    Closed,
    #[error("could not watch the vault for changes: {0}")]
    Watch(#[from] notify::Error),
    #[error("{0} does not exist")]
    NotFound(VaultPath),
    #[error("{0} already exists")]
    AlreadyExists(VaultPath),
    #[error("{0} is a folder")]
    IsFolder(VaultPath),
    #[error("{0} is not UTF-8 text")]
    NotUtf8(VaultPath),
    #[error("{0} goes through a symbolic link")]
    Symlink(VaultPath),
    #[error("{0:?} is managed by the vault itself")]
    Reserved(VaultPath),
    /// The permission of [`crate::Vault::set_permission`] refused it. Nothing was written.
    #[error("your access to this vault does not let you change {0}")]
    ReadOnly(VaultPath),
    #[error("{from} cannot move into itself at {to}")]
    IntoItself { from: VaultPath, to: VaultPath },
    /// The file changed after the caller read it. Nothing was written.
    #[error("{path} changed since revision {expected}")]
    Conflict {
        path: VaultPath,
        expected: Revision,
        current: Revision,
    },
    #[error("{path} does not hold the expected JSON: {source}")]
    InvalidState {
        path: VaultPath,
        source: serde_json::Error,
    },
    #[error("{}: {source}", .location.display())]
    Io {
        location: PathBuf,
        source: io::Error,
    },
}

impl Error {
    pub(crate) fn io(location: &Path, source: io::Error) -> Self {
        Self::Io {
            location: location.to_owned(),
            source,
        }
    }

    pub(crate) fn at(path: &VaultPath, location: &Path, source: io::Error) -> Self {
        match source.kind() {
            io::ErrorKind::NotFound => Self::NotFound(path.clone()),
            io::ErrorKind::AlreadyExists => Self::AlreadyExists(path.clone()),
            io::ErrorKind::IsADirectory => Self::IsFolder(path.clone()),
            _ => Self::io(location, source),
        }
    }
}
