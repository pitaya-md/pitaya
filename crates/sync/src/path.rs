use language::tr;
use std::{borrow::Borrow, fmt, str::FromStr, sync::Arc};

use thiserror::Error;

use crate::text::nfc;

/// A file's key on the server: a relative path in exactly the spelling the server uses.
///
/// `vault::VaultPath` normalizes to NFC and a server key may not be normalized, so a file has to be
/// addressed on the server with this type and on disk with `VaultPath`.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SyncPath(Arc<str>);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum InvalidSyncPath {
    #[error("{}", tr!("the path is empty"))]
    Empty,
    #[error("{}", tr!("the path is absolute"))]
    Absolute,
    #[error("{}", tr!("the path has an empty, `.` or `..` component"))]
    Component,
    #[error("{}", tr!("the path contains a backslash or a NUL character"))]
    Character,
}

impl SyncPath {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Returns the NFC spelling, which is the one on disk, when the server uses another one.
    pub fn recomposed(&self) -> Option<Self> {
        let composed = nfc(&self.0);
        (*composed != *self.0).then(|| Self(composed.into()))
    }
}

impl FromStr for SyncPath {
    type Err = InvalidSyncPath;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        if raw.is_empty() {
            return Err(InvalidSyncPath::Empty);
        }
        if raw.contains(['\\', '\0']) {
            return Err(InvalidSyncPath::Character);
        }
        let has_drive =
            matches!(raw.as_bytes(), [drive, b':', b'/', ..] if drive.is_ascii_alphabetic());
        if raw.starts_with('/') || has_drive {
            return Err(InvalidSyncPath::Absolute);
        }
        if raw.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return Err(InvalidSyncPath::Component);
        }
        Ok(Self(raw.into()))
    }
}

impl Borrow<str> for SyncPath {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SyncPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl fmt::Debug for SyncPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, formatter)
    }
}
