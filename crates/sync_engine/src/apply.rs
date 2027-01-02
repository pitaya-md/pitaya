//! Changes from the server on their way to the vault.

use language::{Text, tr};
use merge::{
    LastWord, Merge, is_json_config, is_mergeable, merge_additions, merge_all_additions, merge_file,
};
use rustc_hash::FxHashMap;
use sync::{ContentHash, SyncPath};
use sync_client::{Content, Error as ServerError};
use vault::{Error as VaultError, VaultPath};

use crate::{
    ActivityKind, Engine,
    engine::{Outcome, QUICK_ATTEMPTS, QUIET},
    erase::is_live,
    error::Result,
    live::Live,
    local::{Local, hash_of, sync_path},
    store::{FileRecord, Mark},
    written_again::without,
};

const BATCH_FILES: usize = 50;
/// Leaves room for the rest of the name of a copy, because most systems allow 255 bytes.
const COPIED_NAME_BYTES: usize = 180;
/// How many characters tell the copies of one file apart. A name that is taken gets more.
const COPY_MARK: usize = 4;
const BATCH_BYTES: u64 = 32 * 1024 * 1024;
const LOST_CONTENT: Text = tr!(
    "the server lists this file but lost its content. Change the file on a device that still has \
     it, and it syncs again"
);

/// A file whose version on the server has to come in.
pub(crate) struct Download {
    pub path: SyncPath,
    pub place: VaultPath,
    pub size: u64,
    /// Whether the vault had the file when it was compared.
    pub was_here: bool,
}

/// Whether `whole` has every line of `part`, in the same order.
fn contains(whole: &[u8], part: &[u8]) -> bool {
    let mut lines = whole.split(|&byte| byte == b'\n');
    part.split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .all(|line| lines.any(|other| other == line))
}

impl Engine {
    pub(crate) fn download(&mut self, files: Vec<Download>) -> Result<()> {
        let mut files = files.into_iter().peekable();
        while files.peek().is_some() {
            let mut group = Vec::new();
            let mut bytes = 0;
            while let Some(file) =
                files.next_if(|file| group.is_empty() || bytes + file.size <= BATCH_BYTES)
            {
                bytes += file.size;
                group.push(file);
                if group.len() == BATCH_FILES {
                    break;
                }
            }
            self.check_halt()?;
            if group.len() > 1 && self.has_batches {
                self.download_group(group)?;
            } else {
                for file in group {
                    self.check_halt()?;
                    let content = self.files.download(&file.path, None);
                    self.receive(&file, content)?;
                }
            }
        }
        Ok(())
    }

    fn download_group(&mut self, group: Vec<Download>) -> Result<()> {
        let paths: Vec<_> = group.iter().map(|file| file.path.clone()).collect();
        let mut arrived = FxHashMap::default();
        let result = self.files.download_many(&paths, |path, content| {
            arrived.insert(path, content);
        });
        match &result {
            Err(ServerError::NotFound | ServerError::Rejected(_)) if arrived.is_empty() => {
                self.has_batches = false;
                return Ok(());
            }
            _ => {}
        }
        for file in group {
            match arrived.remove(&file.path) {
                Some(content) => self.receive(&file, content)?,
                None if result.is_ok() => self.again(&file.path)?,
                None => {}
            }
        }
        Ok(result?)
    }

    fn receive(&mut self, file: &Download, content: Result<Content, ServerError>) -> Result<()> {
        let path = &file.path;
        let outcome = match content {
            Ok(content) => {
                let version = content.version;
                let outcome = self.integrate(file, content)?;
                // An older record can still be there when nothing was written.
                let record = self.store.file(path);
                if record.is_some_and(|record| record.version == Some(version))
                    && matches!(self.look(&file.place), Local::File(_))
                {
                    self.end_loss(path)?;
                }
                outcome
            }
            Err(ServerError::NotFound) if self.has_lost_content(path)? => {
                Outcome::Later(LOST_CONTENT.into())
            }
            Err(error) => self.outcome_of(error)?,
        };
        self.finish(path, outcome)
    }

    /// Whether the server still lists a file, after it failed to send the text a few times.
    fn has_lost_content(&self, path: &SyncPath) -> Result<bool> {
        let attempts = self.store.todos().get(path).map(|todo| todo.attempts);
        if attempts.is_none_or(|attempts| attempts < QUICK_ATTEMPTS) {
            return Ok(false);
        }
        match self.info(path) {
            Ok(file) => Ok(file.is_some_and(|file| is_live(&file))),
            Err(ServerError::NotFound | ServerError::NoAccess(_)) => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    /// Brings one version from the server into the vault.
    fn integrate(&mut self, file: &Download, remote: Content) -> Result<Outcome> {
        let (path, place) = (&file.path, &file.place);
        let known = self.store.file(path).cloned().unwrap_or_default();
        if known.version > Some(remote.version) {
            return Ok(Outcome::Again);
        }
        let record = FileRecord {
            version: Some(remote.version),
            ancestor: Some(remote.hash),
            ..FileRecord::default()
        };
        self.save_shared(path, place);
        let local = match self.look(place) {
            Local::Blocked(reason) => return Ok(Outcome::Later(reason)),
            // The vault tells in a moment whether it was renamed or deleted.
            Local::Missing if file.was_here => return Ok(Outcome::Until(self.now() + QUIET)),
            Local::Missing => {
                let outcome = self.write(path, place, None, &remote.bytes, record)?;
                if matches!(outcome, Outcome::Done) && self.store.has_mark(path, Mark::Deleted)? {
                    self.store.unmark(path, Mark::Deleted)?;
                }
                return self.logged(outcome, ActivityKind::Downloaded, path, "");
            }
            Local::File(seen) => seen.hash,
        };
        if local == remote.hash {
            self.settle(path, remote.hash, remote.version)?;
            return Ok(Outcome::Done);
        }
        let current = match self.vault.read_bytes(place) {
            Ok(blob) if ContentHash::of(&blob.bytes) == local => blob.bytes,
            _ => return Ok(Outcome::Again),
        };
        let written_again = self.written_again(path, &current, &remote.bytes);
        if known.ancestor == Some(local) && written_again.is_empty() {
            let outcome = self.write(path, place, Some(local), &remote.bytes, record)?;
            return self.logged(outcome, ActivityKind::Downloaded, path, "");
        }
        if !self.access()?.can_write(path) {
            let undone = ActivityKind::Restored;
            return self.take_remote(path, place, &current, &remote, record, undone);
        }
        if !is_mergeable(path.as_str()) {
            return self.keep_both(path, place, &remote, record);
        }
        let ancestor = match self.ancestor(path) {
            Ok(ancestor) => ancestor,
            Err(error) => return self.outcome_of(error),
        };
        let is_config = is_json_config(path.as_str());
        let ancestor = ancestor.map(|ancestor| match written_again.is_empty() {
            true => ancestor,
            false => without(&ancestor, &written_again),
        });
        let ancestor = ancestor.or_else(|| is_config.then(|| b"{}".to_vec()));
        let mut merge = merge_file(path.as_str(), ancestor.as_deref(), &current, &remote.bytes);
        if let (Merge::Conflict(_), Some(ancestor), false) = (&merge, &ancestor, is_config) {
            let last = match self.store.has_mark(path, Mark::Live)? {
                true => LastWord::Unfinished,
                false => LastWord::Whole,
            };
            // What several people add live at one place stands beside each other. With a start that
            // is a guess, changes of the same line can look like that.
            let is_owed = self.store.adopted(path)? == Some(remote.version);
            let is_guess = self.guessed_starts.get(path) == Some(&remote.version);
            let leads = matches!(self.live.get(path), Some(Live::Leader { .. }));
            merge = match is_owed || (leads && !is_guess) {
                true => merge_all_additions(ancestor, &current, &remote.bytes, last),
                false => merge_additions(ancestor, &current, &remote.bytes, last),
            };
        }
        match merge {
            Merge::Clean(merged) => {
                let merged = merged.into_owned();
                let is_remote = ContentHash::of(&merged) == remote.hash;
                let outcome = self.write(path, place, Some(local), &merged, record)?;
                let outcome = self.logged(outcome, ActivityKind::Merged, path, "")?;
                match outcome {
                    Outcome::Done if !is_remote => {
                        self.keep_start(path, remote.hash, &remote.bytes)?;
                        self.note(path, false)?;
                        Ok(Outcome::Again)
                    }
                    outcome => Ok(outcome),
                }
            }
            Merge::Conflict(_) if is_config => {
                let replaced = ActivityKind::Replaced;
                self.take_remote(path, place, &current, &remote, record, replaced)
            }
            Merge::Conflict(_) if ancestor.is_none() && contains(&current, &remote.bytes) => {
                self.store.set_file(path, record)?;
                Ok(Outcome::Again)
            }
            Merge::Conflict(_) if ancestor.is_none() && contains(&remote.bytes, &current) => {
                let outcome = self.write(path, place, Some(local), &remote.bytes, record)?;
                self.logged(outcome, ActivityKind::Merged, path, "")
            }
            Merge::Conflict(merged) => {
                let record = FileRecord {
                    conflict: Some(ContentHash::of(&merged)),
                    ..record
                };
                let outcome = self.write(path, place, Some(local), &merged, record)?;
                if matches!(outcome, Outcome::Done) {
                    self.keep_start(path, remote.hash, &remote.bytes)?;
                }
                self.logged(outcome, ActivityKind::Conflicted, path, "")
            }
        }
    }

    /// Replaces a file that cannot be merged, after keeping what was in it.
    fn take_remote(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
        current: &[u8],
        remote: &Content,
        record: FileRecord,
        kind: ActivityKind,
    ) -> Result<Outcome> {
        if self.has_unsaved(place) {
            return Ok(Outcome::Later(
                tr!("it is open with unsaved changes").into(),
            ));
        }
        if let Err(error) = self.vault.get()?.keep_draft(place, None, current) {
            return Ok(Outcome::Later(error.to_string()));
        }
        let local = Some(ContentHash::of(current));
        let outcome = self.write(path, place, local, &remote.bytes, record)?;
        self.logged(outcome, kind, path, "")
    }

    /// Two versions of an attachment cannot be merged, so the one from the server gets a file of
    /// its own, and the one from here stays and is uploaded next.
    fn keep_both(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
        remote: &Content,
        record: FileRecord,
    ) -> Result<Outcome> {
        let copy = match self.save_copy(place, &remote.bytes) {
            Ok(copy) => copy,
            Err(reason) => return Ok(Outcome::Later(reason)),
        };
        self.store.set_file(path, record)?;
        if let Some(copy) = sync_path(&copy) {
            self.note(&copy, false)?;
        }
        self.log(ActivityKind::KeptBoth, path.as_str(), copy.as_str())?;
        Ok(Outcome::Again)
    }

    /// Saves a version under a name that no other device gives to a file and that sync never had to
    /// do with here. Another device can delete or rename a file with the same content at any time,
    /// so this must not lean on one.
    fn save_copy(&self, place: &VaultPath, content: &[u8]) -> Result<VaultPath, String> {
        let device = self.files.client().device_id();
        let device = device.map_err(|error| error.to_string())?;
        let hash = ContentHash::of(content);
        let mark = ContentHash::of(format!("{device} {hash}").as_bytes()).to_string();
        let (stem, extension) = place.split_extension();
        let end = stem.floor_char_boundary(COPIED_NAME_BYTES);
        let stem = stem[..end].trim_end();
        let extension = extension.map_or_else(String::new, |extension| format!(".{extension}"));
        let folder = match place.as_str().rsplit_once('/') {
            Some((folder, _)) => format!("{folder}/"),
            None => String::new(),
        };
        for length in COPY_MARK..mark.len() {
            let mark = &mark[..length];
            let name = format!("{folder}{stem} (other version {mark}){extension}");
            let copy = VaultPath::parse(&name).map_err(|error| error.to_string())?;
            let path = sync_path(&copy).ok_or(tr!("the name of the copy cannot sync"))?;
            if self.store.file(&path).is_some() || self.store.leaving(&path).is_some() {
                continue;
            }
            let vault = self.vault.get().map_err(|error| error.to_string())?;
            match vault.create(&copy, content) {
                Ok(saved) => return Ok(saved.path),
                Err(VaultError::AlreadyExists(_)) => {
                    let there = self.vault.read_bytes(&copy);
                    if there.is_ok_and(|there| there.bytes == content) {
                        return Ok(copy);
                    }
                }
                Err(error) => return Err(error.to_string()),
            }
        }
        Err(tr!("every name for the copy is taken").into())
    }

    /// Repeats a deletion from another device, if the file is still what that device deleted.
    pub(crate) fn trash(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
        seen: ContentHash,
    ) -> Result<Outcome> {
        match self.info(path) {
            Ok(Some(file)) if is_live(&file) => return Ok(Outcome::Again),
            Ok(_) => {}
            Err(error) => return self.outcome_of(error),
        }
        if !self.recent_access()?.can_read(path) {
            self.store.remove_file(path)?;
            return Ok(Outcome::Done);
        }
        if let Some(outcome) = self.move_to_trash(place, seen)? {
            return Ok(outcome);
        }
        self.store.remove_file(path)?;
        self.logged(Outcome::Done, ActivityKind::TrashedHere, path, "")
    }

    /// Moves a file to the trash of this device, if it still has this content. Returns what to do
    /// when it cannot go now.
    pub(crate) fn move_to_trash(
        &mut self,
        place: &VaultPath,
        content: ContentHash,
    ) -> Result<Option<Outcome>> {
        if self.has_unsaved(place) {
            let reason = tr!("it is open with unsaved changes").into();
            return Ok(Some(Outcome::Later(reason)));
        }
        let blob = match self.vault.read_bytes(place) {
            Ok(blob) if blob.path == *place && hash_of(blob.revision) == Some(content) => blob,
            _ => return Ok(Some(Outcome::Again)),
        };
        match self.vault.get()?.delete_version(place, blob.revision) {
            Ok(_) => self.report_config(place)?,
            Err(VaultError::Conflict { .. } | VaultError::NotFound(_)) => {
                return Ok(Some(Outcome::Again));
            }
            Err(error) => return Ok(Some(Outcome::Later(error.to_string()))),
        }
        self.remove_emptied_folders(place)?;
        self.now();
        Ok(None)
    }

    /// The server knows no folders, so nothing else says that a folder went away on the device that
    /// this repeats. A folder that stays does no harm.
    pub(crate) fn remove_emptied_folders(&self, place: &VaultPath) -> Result<()> {
        if let Err(error) = self.vault.get()?.remove_emptied_folders(place) {
            log::warn!("an empty folder stays: {error}");
        }
        Ok(())
    }

    pub(crate) fn logged(
        &mut self,
        outcome: Outcome,
        kind: ActivityKind,
        path: &SyncPath,
        detail: &str,
    ) -> Result<Outcome> {
        if matches!(outcome, Outcome::Done) {
            self.log(kind, path.as_str(), detail)?;
        }
        Ok(outcome)
    }
}
