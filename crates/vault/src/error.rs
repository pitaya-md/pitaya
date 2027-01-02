use language::tr;
use std::{
    io,
    path::{Path, PathBuf},
};

use thiserror::Error;

use crate::{note::Revision, path::VaultPath};

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("{}", tr!("{path} is not a folder", path = .0.display()))]
    NotAFolder(PathBuf),
    #[error("{}", tr!("{path} is already open in another window or process", path = .0.display()))]
    AlreadyOpen(PathBuf),
    /// The vault was moved, deleted or unmounted after it was opened. Nothing was written.
    #[error("{}", tr!("the vault folder {path} is gone", path = .0.display()))]
    RootLost(PathBuf),
    #[error("{}", tr!("some folders of the vault {path} could not be read", path = .0.display()))]
    Incomplete(PathBuf),
    #[error("{}", tr!("the vault was closed"))]
    Closed,
    #[error("{}", tr!("could not watch the vault for changes: {error}", error = .0))]
    Watch(#[from] notify::Error),
    #[error("{}", tr!("{path} does not exist", path = .0))]
    NotFound(VaultPath),
    #[error("{}", tr!("{path} already exists", path = .0))]
    AlreadyExists(VaultPath),
    #[error("{}", tr!("{path} is a folder", path = .0))]
    IsFolder(VaultPath),
    #[error("{}", tr!("{path} is not UTF-8 text", path = .0))]
    NotUtf8(VaultPath),
    #[error("{}", tr!("{path} goes through a symbolic link", path = .0))]
    Symlink(VaultPath),
    #[error("{}", tr!("{path:?} is managed by the vault itself", path = .0))]
    Reserved(VaultPath),
    /// The permission of [`crate::Vault::set_permission`] refused it. Nothing was written.
    #[error("{}", tr!("your access to this vault does not let you change {path}", path = .0))]
    ReadOnly(VaultPath),
    #[error("{}", tr!("{from} cannot move into itself at {to}"))]
    IntoItself { from: VaultPath, to: VaultPath },
    /// The file changed after the caller read it. Nothing was written.
    #[error("{}", tr!("{path} changed since revision {expected}"))]
    Conflict {
        path: VaultPath,
        expected: Revision,
        current: Revision,
    },
    #[error("{}", tr!("{path} does not hold the expected JSON: {source}"))]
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
