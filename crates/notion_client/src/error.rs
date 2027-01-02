use language::tr;
use std::{
    io,
    path::{Path, PathBuf},
};

use secrets::SecretError;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What went wrong, in words for the person. None of them has the key or the address of a file, which
/// opens it for an hour.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{}", tr!("Notion did not accept this key. It may have expired, or a part of it is \
                       missing. Copy it again from the Configuration tab of your connection, or \
                       create a new one."))]
    KeyRefused,
    #[error(
        "{}", tr!("This key may not read pages. In the Configuration tab of your connection, \
                   turn on Read content."))]
    MayNotRead,
    #[error("{}", tr!("This page is not shared with your connection. In Notion, open the page, \
                       choose ••• and then Connections, and add yours."))]
    NotShared,
    #[error("{}", tr!("Notion is busy. Wait some minutes, then continue."))]
    Busy,
    #[error("{}", tr!("Notion cannot be reached: {error}", error = .0))]
    Unreachable(String),
    #[error("{}", tr!("Notion answered with an error ({status}): {message}"))]
    Notion { status: u16, message: String },
    #[error("{}", tr!("Notion answered with something that cannot be read: {what}", what = .0))]
    Unreadable(String),
    #[error("{}", tr!("stopped"))]
    Stopped,
    #[error("{}", tr!("This key belongs to another connection or workspace than the import that \
                       is not finished. Use the key it began with, or discard it and start \
                       again."))]
    OtherAccount,
    #[error("{}", tr!("There is an import from Notion that is not finished. Continue or discard \
                       it first."))]
    Unfinished,
    #[error("{}", tr!("There is no import from Notion to continue."))]
    NothingToContinue,
    #[error("{}", tr!("Another import from Notion is still running. Try again in a moment."))]
    InUse,
    #[error("{}", tr!("could not use {path}: {source}", path = .path.display()))]
    Disk { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Keychain(#[from] SecretError),
}

impl Error {
    pub(crate) fn disk(path: &Path, source: impl Into<io::Error>) -> Self {
        Self::Disk {
            path: path.to_owned(),
            source: source.into(),
        }
    }

    /// Whether it is about one page only, so that the others can still come.
    pub(crate) fn is_of_one(&self) -> bool {
        matches!(
            self,
            Self::NotShared | Self::MayNotRead | Self::Notion { .. } | Self::Unreadable(_)
        )
    }
}
