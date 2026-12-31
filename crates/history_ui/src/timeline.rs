use std::{cmp::Reverse, time::SystemTime};

use vault::{NoteVersion, VersionHash, VersionId};

use crate::RemoteVersion;

/// A text of a note, now or earlier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Version {
    Current,
    Local(NoteVersion),
    Remote(RemoteVersion),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum VersionKey {
    Current,
    Local(VersionId),
    Remote(u64),
}

impl Version {
    pub fn key(&self) -> VersionKey {
        match self {
            Self::Current => VersionKey::Current,
            Self::Local(version) => VersionKey::Local(version.id.clone()),
            Self::Remote(version) => VersionKey::Remote(version.number),
        }
    }

    pub fn saved(&self) -> Option<SystemTime> {
        match self {
            Self::Current => None,
            Self::Local(version) => Some(version.saved),
            Self::Remote(version) => version.saved,
        }
    }

    pub fn has_text_of(&self, other: &Self) -> bool {
        self.hash().is_some() && self.hash() == other.hash()
    }

    fn hash(&self) -> Option<&VersionHash> {
        match self {
            Self::Current => None,
            Self::Local(version) => Some(&version.hash),
            Self::Remote(version) => version.hash.as_ref(),
        }
    }
}

/// All versions of a note, the latest first and before them the current text. The same text twice
/// in a row is one version, and the remote one stands for it, because that names the author.
pub fn timeline(
    local: &[NoteVersion],
    remote: &[RemoteVersion],
    current: &VersionHash,
) -> Vec<Version> {
    let local = local.iter().cloned().map(Version::Local);
    let mut all: Vec<_> = local
        .chain(remote.iter().cloned().map(Version::Remote))
        .collect();
    all.sort_by_key(|version| {
        let number = match version {
            Version::Remote(version) => version.number,
            Version::Current | Version::Local(_) => 0,
        };
        (Reverse(version.saved()), Reverse(number))
    });
    let mut versions = vec![Version::Current];
    let mut last_hash = Some(current.clone());
    for version in all {
        let hash = version.hash().cloned();
        if hash.is_none() || hash != last_hash {
            last_hash = hash;
            versions.push(version);
        } else if let (Some(last @ Version::Local(_)), Version::Remote(_)) =
            (versions.last_mut(), &version)
        {
            *last = version;
        }
    }
    versions
}
