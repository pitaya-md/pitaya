use language::tr;
use std::{io, path::PathBuf};

use thiserror::Error;

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Path(#[from] vault::StatePathError),
    #[error("{}", tr!("{file} does not hold a JSON object: {source}", file = .location.display()))]
    InvalidFile {
        location: PathBuf,
        source: serde_json::Error,
    },
    #[error("{}: {source}", .location.display())]
    Io {
        location: PathBuf,
        source: io::Error,
    },
    #[error("{}", tr!("could not watch the settings for changes: {error}", error = .0))]
    Watch(#[from] notify::Error),
    #[error("{}", tr!("the setting {name} does not exist or cannot have this value", name = .0))]
    InvalidSetting(String),
}

impl Error {
    pub(crate) fn invalid_setting(section: &str, key: &str) -> Self {
        Self::InvalidSetting(format!("{section}.{key}"))
    }
}
