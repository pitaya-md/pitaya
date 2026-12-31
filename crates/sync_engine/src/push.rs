//! Changes from the vault on their way to the server.

use std::{
    thread,
    time::{Duration, SystemTime},
};

use sync::{ContentHash, SyncPath};
use sync_client::{Error as ServerError, VaultFiles};
use vault::{Error as VaultError, VaultPath};

use crate::{
    ActivityKind, Engine,
    engine::{LONGEST_RETRY, Outcome, PATIENT_RETRY},
    erase::is_erased,
    error::Result,
    live::{ASK_AGAIN, Live},
    local::{comments_of, seen},
    status::SHORT_WAIT,
    store::{FileRecord, Mark, Seen, milliseconds},
};

const GROUP_BYTES: usize = 32 * 1024 * 1024;
/// What encryption adds to a file.
const SEAL_BYTES: u64 = 28;

struct Parcel {
    path: SyncPath,
    base: u64,
    content: Vec<u8>,
    seen: Seen,
}

impl Parcel {
    fn send(&self, files: &VaultFiles) -> Result<u64, ServerError> {
        files
            .upload(&self.path, &self.content, Some(self.base))
            .map(|result| result.version)
    }
}

impl Engine {
    /// Uploads files that are based on the given versions. Zero stands for a new file.
    pub(crate) fn upload(&mut self, files: Vec<(SyncPath, VaultPath, u64)>) -> Result<()> {
        let mut group: Vec<Parcel> = Vec::new();
        for (path, place, base) in files {
            self.check_halt()?;
            if self.uploads_wait() {
                self.finish(&path, Outcome::Until(self.uploads_due))?;
                continue;
            }
            if self.is_too_large(&place)? {
                let reason = ServerError::VaultFull.to_string();
                self.finish(&path, Outcome::Later(reason))?;
                continue;
            }
            if base > 0
                && let Some(outcome) = self.outdated(&path, base)?
            {
                self.finish(&path, outcome)?;
                continue;
            }
            let Some(parcel) = self.pack(path, &place, base)? else {
                continue;
            };
            while !group.is_empty() && !self.has_room(&group, &parcel) {
                group = self.send(group)?;
            }
            group.push(parcel);
        }
        while !group.is_empty() {
            group = self.send(group)?;
        }
        Ok(())
    }

    fn has_room(&self, group: &[Parcel], parcel: &Parcel) -> bool {
        let limits = self.limits.as_ref();
        let limit = limits.and_then(|limits| limits.max_concurrent_uploads);
        let limit = limit.map_or(usize::MAX, |limit| {
            usize::try_from(limit).unwrap_or(usize::MAX)
        });
        let bytes: usize = group.iter().map(|parcel| parcel.content.len()).sum();
        group.len() < self.uploads_at_once.min(limit) && bytes + parcel.content.len() <= GROUP_BYTES
    }

    fn pack(&mut self, path: SyncPath, place: &VaultPath, base: u64) -> Result<Option<Parcel>> {
        let blob = match self.vault.read_bytes(place) {
            Ok(blob) if blob.path == *place => blob,
            Ok(_) | Err(VaultError::NotFound(_)) => {
                self.again(&path)?;
                return Ok(None);
            }
            Err(error) => {
                self.finish(&path, Outcome::Later(error.to_string()))?;
                return Ok(None);
            }
        };
        let limit = self
            .limits
            .as_ref()
            .and_then(|limits| limits.max_upload_bytes)
            .unwrap_or(u64::MAX);
        if blob.bytes.len() as u64 + SEAL_BYTES > limit {
            let reason = ServerError::TooLarge.to_string();
            self.finish(&path, Outcome::Later(reason))?;
            return Ok(None);
        }
        let seen = seen(&blob.bytes, &blob.stamp);
        if matches!(self.live.get(&path), Some(Live::Leader { .. }))
            && !self.notes.has_reached_others(place, blob.revision)
        {
            self.finish(&path, Outcome::Until(self.now() + ASK_AGAIN))?;
            return Ok(None);
        }
        self.store
            .update_file(&path, |record| record.sent = Some(seen.hash))?;
        Ok(Some(Parcel {
            path,
            base,
            content: blob.bytes,
            seen,
        }))
    }

    /// Returns what still has to go. When the server takes only a part, fewer go at once from then
    /// on, because it asks for a long wait after a refusal.
    fn send(&mut self, mut group: Vec<Parcel>) -> Result<Vec<Parcel>> {
        self.check_halt()?;
        if self.uploads_wait() {
            for parcel in group {
                self.finish(&parcel.path, Outcome::Until(self.uploads_due))?;
            }
            return Ok(Vec::new());
        }
        let rest = group.split_off(self.uploads_at_once.min(group.len()));
        let results: Vec<_> = match group.as_slice() {
            [parcel] => vec![parcel.send(&self.files)],
            parcels => {
                let files = &self.files;
                thread::scope(|scope| {
                    let sending: Vec<_> = parcels
                        .iter()
                        .map(|parcel| scope.spawn(|| parcel.send(files)))
                        .collect();
                    sending
                        .into_iter()
                        .map(|sent| match sent.join() {
                            Ok(result) => result,
                            Err(panic) => std::panic::resume_unwind(panic),
                        })
                        .collect()
                })
            }
        };
        self.now();
        let taken = results.iter().filter(|result| result.is_ok()).count();
        let mut refused = Vec::new();
        let mut stopped = None;
        for (parcel, result) in group.into_iter().zip(results) {
            let outcome = match result {
                Ok(version) => {
                    self.store.set_file(
                        &parcel.path,
                        FileRecord {
                            version: Some(version),
                            ancestor: Some(parcel.seen.hash),
                            seen: Some(parcel.seen),
                            ..FileRecord::default()
                        },
                    )?;
                    self.log(ActivityKind::Uploaded, parcel.path.as_str(), "")?;
                    Outcome::Done
                }
                Err(ServerError::Busy { retry_after }) if retry_after > SHORT_WAIT => {
                    self.hold_uploads(retry_after)?;
                    Outcome::Until(self.uploads_due)
                }
                Err(ServerError::Busy { .. }) if taken > 0 => {
                    refused.push(parcel);
                    continue;
                }
                Err(error @ ServerError::VaultFull) => {
                    let size = parcel.seen.size;
                    let smallest = self.too_large.map_or(size, |(known, _)| known.min(size));
                    self.too_large = Some((smallest, self.now() + LONGEST_RETRY));
                    Outcome::Later(error.to_string())
                }
                Err(error) => match self.outcome_of(error) {
                    Ok(outcome) => outcome,
                    Err(error) => {
                        stopped.get_or_insert(error);
                        continue;
                    }
                },
            };
            self.finish(&parcel.path, outcome)?;
        }
        if !refused.is_empty() {
            self.uploads_at_once = self.uploads_at_once.min(taken);
        }
        refused.extend(rest);
        stopped.map_or(Ok(refused), Err)
    }

    /// Whether a file has no place in the vault, because a smaller one just had none.
    fn is_too_large(&mut self, place: &VaultPath) -> Result<bool> {
        let now = self.now();
        let Some((smallest, _)) = self.too_large.filter(|(_, until)| *until > now) else {
            self.too_large = None;
            return Ok(false);
        };
        let snapshot = self.vault.get()?.snapshot();
        let stamp = snapshot.entry(place).and_then(|entry| entry.stamp());
        Ok(stamp.is_some_and(|stamp| stamp.size >= smallest))
    }

    /// The server limits how much a person sends in an hour, so what others change still arrives.
    fn hold_uploads(&mut self, wait: Duration) -> Result<()> {
        if self.uploads_wait() {
            return Ok(());
        }
        self.set_uploads_due(self.now() + wait.min(PATIENT_RETRY))?;
        let reason = ServerError::Busy { retry_after: wait }.to_string();
        self.log(ActivityKind::Interrupted, "", &reason)
    }

    pub(crate) fn set_uploads_due(&mut self, due: SystemTime) -> Result<()> {
        self.uploads_due = due;
        self.store
            .set_fact("uploads due", &milliseconds(due).to_string())
    }

    fn uploads_wait(&self) -> bool {
        self.uploads_due > self.now()
    }

    /// Makes sure that the server still has what this device wants to replace, and says what else to
    /// do when it does not. The version alone cannot tell, because the versions of a new file at a
    /// path that became free can count from the start again.
    fn outdated(&mut self, path: &SyncPath, version: u64) -> Result<Option<Outcome>> {
        let ancestor = self.store.file(path).and_then(|record| record.ancestor);
        Ok(match self.info(path) {
            Ok(Some(file))
                if file.version == version
                    && (file.deleted || is_erased(&file) || file.checksum == ancestor) =>
            {
                None
            }
            Ok(_) => Some(Outcome::Again),
            Err(error) => Some(self.outcome_of(error)?),
        })
    }

    /// The comments of a note quote it, so their versions go with its versions.
    pub(crate) fn erase_later(&mut self, path: &SyncPath) -> Result<()> {
        self.store.mark(path, Mark::Erase)?;
        if let Some(comments) = comments_of(path)
            && self.store.file(&comments).is_some()
        {
            self.store.mark(&comments, Mark::Erase)?;
            self.look_at_config_soon();
        }
        Ok(())
    }

    pub(crate) fn delete_there(&mut self, path: &SyncPath, version: u64) -> Result<Outcome> {
        self.check_vault()?;
        if !self.looks_missing(path) {
            return Ok(Outcome::Again);
        }
        if let Some(outcome) = self.outdated(path, version)? {
            self.store.unmark(path, Mark::Erase)?;
            return Ok(outcome);
        }
        let is_erased = self.store.has_mark(path, Mark::Erase)? || self.left_sync(path)?;
        if is_erased {
            self.erase_later(path)?;
        } else {
            self.remember_rule(path)?;
        }
        // Without an answer the path can belong to another file by now, and a rename would take that
        // one along.
        self.store.mark(path, Mark::Deleted)?;
        match self.files.delete(path, Some(version)) {
            Ok(()) => {}
            Err(error) => return self.outcome_of(error),
        }
        self.store.remove_file(path)?;
        self.store.unmark(path, Mark::Deleted)?;
        self.outdate_unsynced();
        if self.store.rules().contains_key(path) {
            self.forget_access();
            self.access()?;
        }
        let next = if is_erased {
            Outcome::Again
        } else {
            Outcome::Done
        };
        self.logged(next, ActivityKind::DeletedThere, path, "")
    }

    pub(crate) fn is_unchanged(&self, place: &VaultPath, content: ContentHash) -> bool {
        self.vault
            .read_bytes(place)
            .is_ok_and(|blob| ContentHash::of(&blob.bytes) == content)
    }
}
