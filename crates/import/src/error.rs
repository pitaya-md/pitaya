use language::tr;
use std::{
    io,
    path::{Path, PathBuf},
};

use notes_index::IncomingError;

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("{}", tr!("the import was cancelled"))]
    Cancelled,
    #[error("{}", tr!("not everything could be read: {error}", error = .0))]
    Unfinished(String),
    #[error(
        "{}", tr!("the archive holds far more than its size allows, so it is damaged or not safe \
                   to open"))]
    TooLarge,
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Links(#[from] IncomingError),
    #[error("{}", tr!("could not read {location}: {source}", location = .location.display()))]
    Read {
        location: PathBuf,
        source: io::Error,
    },
    #[error("{}", tr!("could not write {location}: {source}", location = .location.display()))]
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
