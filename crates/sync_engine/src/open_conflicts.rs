//! Conflicts in notes that several people edit at once. They go on writing while a conflict waits
//! for one of them, and what comes to the server meanwhile still has to reach them.

use merge::{
    ConflictSide, LastWord, MergedAround, continues, has_conflict_markers, merge_around_conflicts,
    take_conflict_side, take_decisions,
};
use sync::{ContentHash, SyncPath, wire::RemoteFile};
use vault::VaultPath;

use crate::{
    ActivityKind, Engine,
    compare::READ_ONLY,
    engine::Outcome,
    erase::is_live,
    error::Result,
    local::seen as seen_in,
    store::{FileRecord, Mark},
};

/// Whether `there` came from someone who decided for the local side, so that nothing of this side is
/// missing there. A decision for the other side cannot be told from none.
fn is_decided_by(there: &[u8], here: &[u8]) -> bool {
    let side = |side| take_conflict_side(here, side);
    let (Ok(local), Ok(remote)) = (side(ConflictSide::Local), side(ConflictSide::Remote)) else {
        return false;
    };
    !has_conflict_markers(there) && !continues(&remote, &local) && continues(there, &local)
}

impl Engine {
    /// The markers of a conflict get to everyone who shares the note, but only the computer that
    /// wrote them knows that they wait for a person. Whoever sends the file next has to know too, or
    /// it would send them as text.
    pub(crate) fn find_shared_conflict(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
    ) -> Result<()> {
        let is_known = |record: &FileRecord| record.version.is_none() || record.conflict.is_some();
        if self.store.file(path).is_none_or(is_known) || !self.store.has_mark(path, Mark::Live)? {
            return Ok(());
        }
        let Ok(blob) = self.vault.read_bytes(place) else {
            return Ok(());
        };
        if !has_conflict_markers(&blob.bytes) {
            return Ok(());
        }
        let ancestor = self.ancestor(path)?;
        if ancestor.is_some_and(|ancestor| has_conflict_markers(&ancestor)) {
            return Ok(());
        }
        self.store.update_file(path, |record| {
            record.conflict = Some(ContentHash::of(&blob.bytes));
        })?;
        self.log(ActivityKind::Conflicted, path.as_str(), "")
    }

    /// Brings what is new on the server into a file with an open conflict, and sends what is new
    /// here. What changed at the place of the conflict waits with it.
    pub(crate) fn merge_around(&mut self, path: &SyncPath, place: &VaultPath) -> Result<Outcome> {
        if !self.store.has_mark(path, Mark::Live)? {
            self.index.remove(path);
            return Ok(Outcome::Done);
        }
        let there = match self.ask(path) {
            Ok(there) => there.file,
            Err(error) => return self.outcome_of(error),
        };
        let known = self.store.file(path).cloned().unwrap_or_default();
        let ancestor = match self.ancestor(path) {
            Ok(ancestor) => ancestor,
            Err(error) => return self.outcome_of(error),
        };
        let (Some(newest), Some(ancestor)) = (there, ancestor) else {
            return Ok(Outcome::Done);
        };
        let is_new = newest.checksum != known.ancestor;
        if is_new && Some(newest.version) <= known.version {
            return Ok(Outcome::Done);
        }
        let there = if is_new {
            match self.files.download(path, Some(newest.version)) {
                Ok(there) => there.bytes,
                Err(error) => return self.outcome_of(error),
            }
        } else {
            ancestor.clone()
        };
        if is_new {
            self.save_shared(path, place);
        }
        let Ok(blob) = self.vault.read_bytes(place) else {
            return Ok(Outcome::Again);
        };
        let local = seen_in(&blob.bytes, &blob.stamp);
        if let Some(outcome) = self.stays_apart(path, Some(local), Some(&newest))? {
            return Ok(outcome);
        }
        let here = blob.bytes;
        let base = Some(ContentHash::of(&here));
        if is_new && is_decided_by(&there, &here) {
            let record = FileRecord {
                version: Some(newest.version),
                ancestor: newest.checksum,
                ..FileRecord::default()
            };
            let outcome = self.write(path, place, base, &there, record)?;
            return self.logged(outcome, ActivityKind::Resolved, path, "");
        }
        // Who comes back with a decision finds the markers in the text that the others still have.
        if let Some(text) = take_decisions(&ancestor, &here, &there) {
            let conflict = has_conflict_markers(&text).then(|| ContentHash::of(&text));
            let record = FileRecord { conflict, ..known };
            let outcome = self.write(path, place, base, &text, record)?;
            let outcome = self.logged(outcome, ActivityKind::Resolved, path, "")?;
            return Ok(match outcome {
                Outcome::Done => Outcome::Again,
                outcome => outcome,
            });
        }
        let last = LastWord::Unfinished;
        let Some(merged) = merge_around_conflicts(&ancestor, &here, &there, last) else {
            return Ok(Outcome::Done);
        };
        let start = merged.start.as_deref();
        let record = self.record_around(newest.version, &there, start, &merged.text)?;
        if merged.text != here {
            let outcome = self.write(path, place, base, &merged.text, record)?;
            let outcome = self.logged(outcome, ActivityKind::Merged, path, "")?;
            if !matches!(outcome, Outcome::Done) {
                return Ok(outcome);
            }
        } else if is_new {
            let seen = known.seen;
            self.store.set_file(path, FileRecord { seen, ..record })?;
        }
        if merged.sent == there || has_conflict_markers(&merged.sent) {
            return Ok(Outcome::Done);
        }
        self.send_around(path, &newest, &merged)
    }

    /// What to remember of a file that waits with a conflict in `text`. A `start` is older than what
    /// the server has, so that the rest is merged after the decision.
    fn record_around(
        &mut self,
        version: u64,
        there: &[u8],
        start: Option<&[u8]>,
        text: &[u8],
    ) -> Result<FileRecord> {
        let version = start.map_or(version, |_| version.saturating_sub(1));
        let start = start.unwrap_or(there);
        let ancestor = ContentHash::of(start);
        self.seal_start(ancestor, start)?;
        Ok(FileRecord {
            version: Some(version),
            ancestor: Some(ancestor),
            conflict: Some(ContentHash::of(text)),
            ..FileRecord::default()
        })
    }

    /// Sends what someone wrote beside an open conflict. At the place of the conflict the server
    /// keeps what it has.
    fn send_around(
        &mut self,
        path: &SyncPath,
        newest: &RemoteFile,
        merged: &MergedAround,
    ) -> Result<Outcome> {
        if !self.access()?.can_write(path) {
            return Ok(Outcome::Later(READ_ONLY.to_owned()));
        }
        self.check_halt()?;
        // The versions of a new file at a path that became free can count from the start again.
        match self.info(path) {
            Ok(Some(file))
                if file.version == newest.version
                    && file.checksum == newest.checksum
                    && is_live(&file) => {}
            Ok(_) => return Ok(Outcome::Again),
            Err(error) => return self.outcome_of(error),
        }
        let version = match self.files.upload(path, &merged.sent, Some(newest.version)) {
            Ok(sent) => sent.version,
            Err(error) => return self.outcome_of(error),
        };
        let start = merged.sent_start.as_deref();
        let record = self.record_around(version, &merged.sent, start, &merged.text)?;
        let seen = self.store.file(path).and_then(|known| known.seen);
        self.store.set_file(path, FileRecord { seen, ..record })?;
        self.logged(Outcome::Done, ActivityKind::Uploaded, path, "")
    }
}
