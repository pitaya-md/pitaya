//! What to do with a file, from what is here, what is on the server and what both last agreed on.

use language::{Text, tr};
use merge::has_conflict_markers;
use sync::{
    ContentHash, FileState, LocalFile, PathMap, SyncOp, SyncPath, SyncStatus, plan_full_sync,
    wire::RemoteFile,
};
use sync_client::Error as ServerError;
use vault::VaultPath;

use crate::{
    ActivityKind, Engine, Error,
    apply::Download,
    engine::Outcome,
    erase::{erase, is_erased},
    error::Result,
    local::{Local, Place, note_of, seen as seen_in},
    store::{FileRecord, Mark, Seen},
};

const OTHER_SPELLING: Text =
    tr!("an older version of the app stored this name on the server in another spelling");

const NO_ACCESS: Text = tr!("you do not have access");
pub(crate) const READ_ONLY: Text = tr!("you may only read here");
const UNCLEAR: Text = tr!(
    "a restricted file with this name moved and changed, and several new files have that name. \
     Give all but the restricted one another name"
);

const CANNOT_RENAME: Text = tr!(
    "it has a name on the server that this device cannot use. Give it another name, here or there"
);

/// A file while it is compared.
struct Case {
    path: SyncPath,
    place: VaultPath,
    local: Option<Seen>,
    remote: Option<RemoteFile>,
    /// The version to replace when the file does not exist on the server now.
    free_version: u64,
}

/// What the server has at a path.
pub(crate) struct Remote {
    pub file: Option<RemoteFile>,
    free_version: u64,
    /// Whether the server said so just now.
    is_fresh: bool,
    /// Whether nothing but the trace of an erased file is there, which a rename can have brought.
    is_trace: bool,
}

impl Remote {
    fn assumed(file: Option<RemoteFile>) -> Self {
        Self {
            file,
            free_version: 0,
            is_fresh: false,
            is_trace: false,
        }
    }
}

impl Engine {
    /// Compares some files with the server and does what follows from it.
    pub(crate) fn compare(&mut self, batch: Vec<SyncPath>) -> Result<()> {
        self.settle_trades(&batch)?;
        self.take_detours()?;
        let mut cases = Vec::with_capacity(batch.len());
        for path in batch {
            if self.waits_for_rename(&path)? {
                continue;
            }
            if self.has_name_that_cannot_be_here(&path) {
                self.finish(&path, Outcome::Later(CANNOT_RENAME.into()))?;
                continue;
            }
            if self.is_renamed_there(&path) {
                self.again(&path)?;
                continue;
            }
            let place = match self.place(&path) {
                Place::At(place) => place,
                Place::Ignored => {
                    self.finish(&path, Outcome::Done)?;
                    continue;
                }
                Place::Refused(reason) => {
                    self.refuse(&path, reason)?;
                    continue;
                }
            };
            if let Some(outcome) = self.waits_for_note(&path) {
                self.finish(&path, outcome)?;
                continue;
            }
            if self.clear_lost(&path, &place)? {
                continue;
            }
            if self.store.has_mark(&path, Mark::Rewound)? {
                match self.find_base_again(&path, &place) {
                    Err(Error::Server(error)) => {
                        let outcome = self.outcome_of(error)?;
                        self.finish(&path, outcome)?;
                        continue;
                    }
                    done => done?,
                }
            }
            if self.is_held_live(&path, &place)? {
                continue;
            }
            match self.look(&place) {
                Local::Blocked(reason) => self.finish(&path, Outcome::Later(reason))?,
                Local::Missing => cases.push((path, place, None)),
                Local::File(seen) => cases.push((path, place, Some(seen))),
            }
        }
        let is_changing = |(path, _, local): &(SyncPath, VaultPath, Option<Seen>)| {
            local.is_some() != self.store.file(path).is_some()
        };
        let is_renamed_twice = |(path, ..): &(SyncPath, VaultPath, Option<Seen>)| {
            let from = self.store.renames().get(path);
            from.is_some_and(|from| self.looks_missing(from))
        };
        if cases.iter().any(is_changing)
            || cases.iter().any(is_renamed_twice)
            || !self.unclear.is_empty()
        {
            self.find_waiting_moves()?;
        }
        if cases
            .iter()
            .any(|(path, _, local)| local.is_some() && self.store.file(path).is_none())
        {
            self.send_renames()?;
        }

        let mut ready = Vec::with_capacity(cases.len());
        for (path, place, _) in cases {
            if let Some(case) = self.prepare(path, place)? {
                ready.push(case);
            }
        }
        self.carry_out(ready)
    }

    /// Learns both sides of one file. Returns `None` when there is nothing left to compare.
    fn prepare(&mut self, path: SyncPath, place: VaultPath) -> Result<Option<Case>> {
        self.check_halt()?;
        let mut paths = note_of(&path).into_iter().chain([path.clone()]);
        if paths.any(|path| self.unclear.contains(&path)) {
            self.finish(&path, Outcome::Later(UNCLEAR.into()))?;
            return Ok(None);
        }
        if self.waits_for_rename(&path)? || !self.send_rename(&path)? {
            return Ok(None);
        }
        self.find_shared_conflict(&path, &place)?;
        if self.is_undecided(&path, &place)? {
            let outcome = self.merge_around(&path, &place)?;
            self.finish(&path, outcome)?;
            return Ok(None);
        }
        let mut remote = match self.ask(&path) {
            Ok(remote) => remote,
            Err(error) => {
                let is_refused = matches!(error, ServerError::NoAccess(_));
                let outcome = self.outcome_of(error)?;
                if is_refused
                    && let Some(from) = self.store.finish_learned_rename(&path)?
                    && !self.access()?.can_read(&path)
                {
                    self.lose(&from)?;
                }
                let outcome = match outcome {
                    _ if is_refused && self.is_out_of_reach(&path)? => Outcome::Done,
                    _ if is_refused && !self.access()?.can_read(&path) => {
                        Outcome::Later(NO_ACCESS.into())
                    }
                    outcome => outcome,
                };
                self.finish(&path, outcome)?;
                return Ok(None);
            }
        };
        if remote.is_trace && self.access()?.can_write(&path) {
            // With its version, so that a note that came there meanwhile stays.
            let outcome = match self.files.delete(&path, Some(remote.free_version)) {
                Ok(()) => Outcome::Again,
                Err(error) => self.outcome_of(error)?,
            };
            self.finish(&path, outcome)?;
            return Ok(None);
        }
        if self.store.has_mark(&path, Mark::Erase)? && !self.erase_there(&path, &place, &remote)? {
            return Ok(None);
        }
        let is_outdated = !remote.is_fresh
            && remote.file.as_ref().is_some_and(|file| {
                let record = self.store.file(&path);
                record.is_some_and(|record| record.version > Some(file.version))
            });
        if is_outdated {
            remote = self.ask_now(&path)?;
        }
        let Remote {
            file: remote,
            free_version,
            ..
        } = remote;
        if remote.is_none() && self.may_have_moved_on(&path) {
            self.again(&path)?;
            return Ok(None);
        }
        if let Some(from) = self.store.renames().get(&path).cloned() {
            let was_live = self.live.contains_key(&path);
            if let Some(refused) = self.take_rename(&path, &place, remote.as_ref())? {
                self.finish(&path, refused)?;
                self.note(&from, true)?;
                return Ok(None);
            }
            // Who has a shared note open gets its text from the others, not from here. A conflict that
            // waits for a person came along with the note.
            let is_live_now = !was_live && self.live.contains_key(&path);
            let record = self.store.file(&path);
            if is_live_now || record.is_some_and(|record| record.conflict.is_some()) {
                self.again(&path)?;
                return Ok(None);
            }
        }
        let local = match self.look(&place) {
            Local::File(seen) => {
                self.show_to_vault(&place, Some(seen))?;
                if self.store.has_mark(&path, Mark::Deleted)? {
                    self.store.unmark(&path, Mark::Deleted)?;
                }
                Some(seen)
            }
            Local::Missing => {
                self.show_to_vault(&place, None)?;
                None
            }
            Local::Blocked(reason) => {
                self.finish(&path, Outcome::Later(reason))?;
                return Ok(None);
            }
        };
        if remote.is_none() && local.is_some() && self.store.is_held(&path) {
            self.finish(&path, Outcome::Later(OTHER_SPELLING.into()))?;
            return Ok(None);
        }
        if remote.is_none()
            && let Some(seen) = local
            && let Some(outcome) = self.withhold(&path, &place, seen)?
        {
            self.finish(&path, outcome)?;
            return Ok(None);
        }
        if let Some(outcome) = self.stays_apart(&path, local, remote.as_ref())? {
            self.finish(&path, outcome)?;
            return Ok(None);
        }
        self.update_record(&path, local.map(|seen| seen.hash), remote.as_ref())?;
        if let (Some(remote), Some(_)) = (&remote, local) {
            self.end_loss(&path)?;
            self.start_from_shared(&path, remote)?;
        }
        if remote.is_none() && local.is_none() {
            self.store.remove_file(&path)?;
            self.finish(&path, Outcome::Done)?;
            return Ok(None);
        }
        Ok(Some(Case {
            path,
            place,
            local,
            remote,
            free_version,
        }))
    }

    /// Whether a renamed file is gone from its new name, and the changes have not been read since.
    /// They tell whether it has yet another name or was deleted.
    fn may_have_moved_on(&mut self, path: &SyncPath) -> bool {
        if !self.store.renames().contains_key(path) || !self.asked_again.insert(path.clone()) {
            return false;
        }
        self.server_due = self.now();
        true
    }

    /// Whether the file still waits for a person. An edit that removes the markers decides it, and
    /// the server is asked again after that.
    fn is_undecided(&mut self, path: &SyncPath, place: &VaultPath) -> Result<bool> {
        let Some(conflict) = self.store.file(path).and_then(|record| record.conflict) else {
            return Ok(false);
        };
        let Ok(blob) = self.vault.read_bytes(place) else {
            self.index.remove(path);
            self.note(path, true)?;
            self.store
                .update_file(path, |record| record.conflict = None)?;
            return Ok(false);
        };
        let seen = seen_in(&blob.bytes, &blob.stamp);
        let has_markers = has_conflict_markers(&blob.bytes);
        if seen.hash == conflict || has_markers {
            self.store.update_file(path, |record| {
                record.conflict = Some(seen.hash);
                record.seen = Some(seen);
            })?;
            return Ok(true);
        }
        self.index.remove(path);
        self.note(path, true)?;
        self.store
            .update_file(path, |record| record.conflict = None)?;
        self.log(ActivityKind::Resolved, path.as_str(), "")?;
        Ok(false)
    }

    /// What the server has at a path. A file that changed only here is taken to be as it was,
    /// because the server checks the version when it gets a change. A known file that is missing in
    /// a list may have moved between two pages of it.
    pub(crate) fn ask(&mut self, path: &SyncPath) -> Result<Remote, ServerError> {
        let listed = self.index.remove(path);
        let record = self.store.file(path);
        if listed
            .as_ref()
            .and_then(Option::as_ref)
            .is_some_and(is_erased)
        {
            return self.ask_now(path);
        }
        if let Some(listed) = listed
            && (listed.is_some() || record.is_none())
        {
            return Ok(Remote::assumed(listed));
        }
        let must_ask = self
            .store
            .todos()
            .get(path)
            .is_some_and(|todo| todo.asks_server)
            || self.store.is_held(path)
            || match record {
                Some(record) => {
                    record.sent.is_some() || record.is_doubtful || record.version.is_none()
                }
                None => self.looks_missing(path),
            };
        if must_ask {
            return self.ask_now(path);
        }
        let assumed = record.map(|record| RemoteFile {
            path: path.clone(),
            checksum: record.ancestor,
            version: record.version.unwrap_or_default(),
            snapshot_id: None,
            deleted: false,
            size: None,
            content_type: None,
            created_at: None,
            created_by: None,
            updated_at: None,
            last_modified_by: None,
            last_device_id: None,
        });
        Ok(Remote::assumed(assumed))
    }

    fn ask_now(&self, path: &SyncPath) -> Result<Remote, ServerError> {
        let found = self.info(path)?;
        let is_trace = found
            .as_ref()
            .is_some_and(|file| !file.deleted && is_erased(file));
        let (file, free_version) = match found {
            Some(file) if file.deleted || is_erased(&file) => (None, file.version),
            Some(file) => (Some(file), 0),
            None => (None, 0),
        };
        Ok(Remote {
            file,
            free_version,
            is_fresh: true,
            is_trace,
        })
    }

    /// Goes on with a file whose versions have to go. Returns whether to compare it as usual.
    fn erase_there(&mut self, path: &SyncPath, place: &VaultPath, remote: &Remote) -> Result<bool> {
        if remote.file.is_some() {
            let is_leaving =
                self.store.file(path).is_some() && matches!(self.look(place), Local::Missing);
            if !is_leaving {
                self.store.unmark(path, Mark::Erase)?;
            }
            return Ok(true);
        }
        let outcome = match erase(&self.files, path) {
            Ok(is_gone) => {
                self.store.unmark(path, Mark::Erase)?;
                if is_gone {
                    self.log(ActivityKind::Erased, path.as_str(), "")?;
                    self.has_new_space = true;
                }
                Outcome::Again
            }
            Err(error) => self.outcome_of(error)?,
        };
        self.finish(path, outcome)?;
        Ok(false)
    }

    fn carry_out(&mut self, cases: Vec<Case>) -> Result<()> {
        let mut remote = Vec::new();
        let mut states = PathMap::default();
        let mut local = PathMap::default();
        for case in &cases {
            remote.extend(case.remote.clone());
            if let Some(record) = self.store.file(&case.path) {
                states.insert(case.path.clone(), state_of(record));
            }
            if let Some(seen) = case.local {
                let file = LocalFile {
                    hash: seen.hash,
                    mtime_ms: 0,
                    size: seen.size,
                };
                local.insert(case.path.clone(), file);
            }
        }
        let access = self.access()?;
        let plan = plan_full_sync(&remote, &states, &local, &self.rules, &access);

        for settled in &plan.settled {
            self.settle(&settled.path, settled.file.hash, settled.version)?;
        }
        let mut open: PathMap<Case> = cases
            .into_iter()
            .map(|case| (case.path.clone(), case))
            .collect();
        for path in &plan.read_only {
            open.shift_remove(path);
            self.finish(path, Outcome::Later(READ_ONLY.into()))?;
        }
        let mut downloads = Vec::new();
        let mut uploads = Vec::new();
        let mut deletions = Vec::new();
        for op in plan.ops {
            let (kind, path) = match op {
                SyncOp::Download { path, .. } => (&mut downloads, path),
                SyncOp::Upload { path } => (&mut uploads, path),
                SyncOp::DeleteLocal { path } | SyncOp::DeleteRemote { path } => {
                    (&mut deletions, path)
                }
                SyncOp::RenameLocal { .. } => continue,
            };
            if let Some(case) = open.shift_remove(&path) {
                kind.push(case);
            }
        }
        let mut allowed = Vec::with_capacity(uploads.len());
        for case in uploads {
            match self.opens_comments(&case.path)? {
                Some(outcome) => self.finish(&case.path, outcome)?,
                None => allowed.push(case),
            }
        }
        for (path, case) in &open {
            let outcome = if case.local.is_some() && !access.can_read(path) {
                Outcome::Later(NO_ACCESS.into())
            } else {
                Outcome::Done
            };
            self.finish(path, outcome)?;
        }
        self.download(
            downloads
                .into_iter()
                .map(|case| Download {
                    size: case.remote.and_then(|remote| remote.size).unwrap_or(0),
                    was_here: case.local.is_some(),
                    path: case.path,
                    place: case.place,
                })
                .collect(),
        )?;
        for case in deletions {
            self.check_halt()?;
            let outcome = match (&case.local, &case.remote) {
                (Some(seen), _) => self.trash(&case.path, &case.place, seen.hash)?,
                (None, Some(remote)) => self.delete_there(&case.path, remote.version)?,
                (None, None) => Outcome::Done,
            };
            self.finish(&case.path, outcome)?;
        }
        self.upload(
            allowed
                .into_iter()
                .map(|case| {
                    let base = case
                        .remote
                        .map_or(case.free_version, |remote| remote.version);
                    (case.path, case.place, base)
                })
                .collect(),
        )
    }

    /// Records that both sides have the same content.
    pub(crate) fn settle(
        &mut self,
        path: &SyncPath,
        content: ContentHash,
        version: u64,
    ) -> Result<()> {
        let seen = match self.place(path) {
            Place::At(place) => match self.look(&place) {
                Local::File(seen) => Some(seen),
                Local::Missing | Local::Blocked(_) => None,
            },
            Place::Ignored | Place::Refused(_) => None,
        };
        self.store.set_file(
            path,
            FileRecord {
                version: Some(version),
                ancestor: Some(content),
                seen: seen.filter(|seen| seen.hash == content),
                ..FileRecord::default()
            },
        )?;
        self.end_loss(path)
    }

    /// A name that this device cannot store matters only while the server has such a file.
    fn refuse(&mut self, path: &SyncPath, reason: String) -> Result<()> {
        let outcome = match self.ask(path) {
            Ok(remote) if remote.file.is_some() => Outcome::Later(reason),
            Ok(_) => Outcome::Done,
            Err(error) => self.outcome_of(error)?,
        };
        self.finish(path, outcome)
    }

    /// Tells an error that concerns one file from one that stops the round.
    pub(crate) fn outcome_of(&mut self, error: ServerError) -> Result<Outcome> {
        Ok(match error {
            ServerError::NotFound | ServerError::VersionConflict => Outcome::Again,
            ServerError::NoAccess(_) => {
                self.forget_access();
                Outcome::Later(error.to_string())
            }
            ServerError::TooLarge
            | ServerError::VaultFull
            | ServerError::ServerFull
            | ServerError::Rejected(_)
            | ServerError::Unexpected(_)
            | ServerError::Crypto(_) => Outcome::Later(error.to_string()),
            error => return Err(error.into()),
        })
    }
}

fn state_of(record: &FileRecord) -> FileState {
    FileState {
        local_hash: record.ancestor,
        ancestor_hash: record.ancestor,
        local_mtime_ms: None,
        local_size: None,
        server_version: record.version,
        status: SyncStatus::Synced,
    }
}
