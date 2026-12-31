use std::{io, path::PathBuf};

use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Path(#[from] vault::StatePathError),
    #[error("{} does not hold a JSON object: {source}", .location.display())]
    InvalidFile {
        location: PathBuf,
        source: serde_json::Error,
    },
    #[error("{}: {source}", .location.display())]
    Io {
        location: PathBuf,
        source: io::Error,
    },
    #[error("could not watch the settings for changes: {0}")]
    Watch(#[from] notify::Error),
}
