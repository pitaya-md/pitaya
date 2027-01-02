use std::{
    io,
    path::{Path, PathBuf},
};

use notes_index::IncomingError;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the import was cancelled")]
    Cancelled,
    #[error("not everything could be read: {0}")]
    Unfinished(String),
    #[error(
        "the archive holds far more than its size allows, so it is damaged or not safe to open"
    )]
    TooLarge,
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Links(#[from] IncomingError),
    #[error("could not read {}: {source}", .location.display())]
    Read {
        location: PathBuf,
        source: io::Error,
    },
    #[error("could not write {}: {source}", .location.display())]
    Write {
        location: PathBuf,
        source: io::Error,
    },
}

impl ImportError {
    pub(crate) fn read(location: &Path, source: io::Error) -> Self {
        Self::Read {
            location: location.to_owned(),
            source,
        }
    }

    pub fn write(location: &Path, source: io::Error) -> Self {
        Self::Write {
            location: location.to_owned(),
            source,
        }
    }
}
