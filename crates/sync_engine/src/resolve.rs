//! Conflicts that a person decides.

use language::tr;
use merge::{ConflictSide, has_conflict_markers, take_conflict_side};
use sync::{ContentHash, SyncPath};
use thiserror::Error;
use vault::VaultPath;

use crate::{
    ActivityKind, Engine, Error,
    engine::Outcome,
    local::{Place, revision_of, sync_path},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// Takes the version from this device in every contested place.
    KeepLocal,
    /// Takes the version from the other device in every contested place.
    KeepRemote,
    /// Takes the text that the person made of both.
    Use(String),
}

/// Both versions of a file that waits for a decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConflictVersions {
    pub local: Vec<u8>,
    pub remote: Vec<u8>,
}

#[derive(Debug, Error)]
pub enum ResolveError {
    #[error("{}", tr!("{note} has no conflict", note = .0))]
    NoConflict(VaultPath),
    /// The markers were edited, so only a person can tell the versions apart.
    #[error("{}", tr!("the conflict markers in {note} are not complete any more", note = .0))]
    Ambiguous(VaultPath),
    #[error("{}", tr!("{note} changed meanwhile", note = .0))]
    Changed(VaultPath),
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Sync(#[from] Error),
}

impl From<sync_client::Error> for ResolveError {
    fn from(error: sync_client::Error) -> Self {
        Self::Sync(error.into())
    }
}

fn marked_side(note: &VaultPath, text: &[u8], side: ConflictSide) -> Result<Vec<u8>, ResolveError> {
    take_conflict_side(text, side).map_err(|_| ResolveError::Ambiguous(note.clone()))
}

impl Engine {
    /// The files that wait for a decision.
    pub fn conflicts(&self) -> Vec<VaultPath> {
        let files = self.store.files().iter();
        let mut conflicts: Vec<_> = files
            .filter(|(_, record)| record.conflict.is_some())
            .filter_map(|(path, _)| match self.place(path) {
                Place::At(place) => Some(place),
                Place::Ignored | Place::Refused(_) => None,
            })
            .collect();
        conflicts.sort_unstable();
        conflicts
    }

    /// The versions that [`Resolution::KeepLocal`] and [`Resolution::KeepRemote`] would leave.
    pub fn conflict_versions(&self, note: &VaultPath) -> Result<ConflictVersions, ResolveError> {
        let path = sync_path(note)
            .filter(|path| self.conflict(path).is_some())
            .ok_or_else(|| ResolveError::NoConflict(note.clone()))?;
        let current = self.vault.read_bytes(note)?.bytes;
        if !has_conflict_markers(&current) {
            return Ok(ConflictVersions {
                local: current,
                remote: self.files.download(&path, None)?.bytes,
            });
        }
        Ok(ConflictVersions {
            local: marked_side(note, &current, ConflictSide::Local)?,
            remote: marked_side(note, &current, ConflictSide::Remote)?,
        })
    }

    fn conflict(&self, path: &SyncPath) -> Option<ContentHash> {
        self.store.file(path)?.conflict
    }

    /// Decides a conflict. The result is an edit like any other, so it works without a connection,
    /// and it is merged when the file changes on the server meanwhile.
    pub fn resolve(
        &mut self,
        note: &VaultPath,
        resolution: Resolution,
    ) -> Result<(), ResolveError> {
        let no_conflict = || ResolveError::NoConflict(note.clone());
        let path = sync_path(note).ok_or_else(no_conflict)?;
        let conflict = self.conflict(&path).ok_or_else(no_conflict)?;
        if self.has_unsaved(note) {
            return Err(ResolveError::Changed(note.clone()));
        }
        let current = self.vault.read_bytes(note)?;
        let is_whole = has_conflict_markers(&current.bytes);
        let content = match resolution {
            Resolution::KeepLocal if is_whole => {
                marked_side(note, &current.bytes, ConflictSide::Local)?
            }
            Resolution::KeepLocal => current.bytes.clone(),
            Resolution::KeepRemote if is_whole => {
                marked_side(note, &current.bytes, ConflictSide::Remote)?
            }
            Resolution::KeepRemote => {
                let remote = self.files.download(&path, None)?;
                self.vault.get()?.keep_draft(note, None, &current.bytes)?;
                remote.bytes
            }
            Resolution::Use(text) => text.into_bytes(),
        };
        if !self.is_unchanged(note, ContentHash::of(&current.bytes)) {
            return Err(ResolveError::Changed(note.clone()));
        }
        log::debug!("resolving the conflict {conflict} in {note}");
        self.note(&path, true)?;
        let mut record = self.store.file(&path).cloned().unwrap_or_default();
        record.conflict = None;
        record.seen = None;
        if revision_of(&content) == current.revision {
            self.store.set_file(&path, record)?;
        } else {
            let base = Some(ContentHash::of(&current.bytes));
            match self.write(&path, note, base, &content, record)? {
                Outcome::Done => {}
                Outcome::Again | Outcome::Later(_) | Outcome::Until(_) => {
                    return Err(ResolveError::Changed(note.clone()));
                }
            }
        }
        self.log(ActivityKind::Resolved, path.as_str(), "")?;
        Ok(())
    }
}
