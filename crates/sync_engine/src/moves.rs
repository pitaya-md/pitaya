//! Renames, which keep the history of a file on the server and the open note on the device.

use language::{Text, tr};
use std::mem;

use merge::is_mergeable;
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{
    ContentHash, PathMap, PathSet, SyncPath,
    wire::{RemoteChange, RemoteChangeKind, RemoteFile},
};
use sync_client::Error as ServerError;
use vault::{Error as VaultError, VaultPath};

use crate::{
    ActivityKind, Engine,
    engine::Outcome,
    erase::{is_erased, is_live},
    error::{Error, Result},
    lineage::Pieces,
    local::{Local, Place, comments_of, note_of, sync_path},
    store::{FileRecord, Mark},
    trades::{OPENS, is_way},
};

pub(crate) const TAKEN: Text =
    tr!("another file has this name on the server now. Give this one another name");

const NAME_IN_USE: Text =
    tr!("it waits for another file, which had this name before and cannot sync yet");

/// The path that a file below `from` has after the rename.
pub(crate) fn moved(path: &SyncPath, from: &str, to: &str) -> Option<SyncPath> {
    let rest = path.as_str().strip_prefix(from)?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    format!("{to}{rest}").parse().ok()
}

/// Adds a rename on the server to those that are still to be repeated here. The old name is the one
/// that the file has here, whatever names it had there in between.
///
/// The server can report a rename again that was repeated here already. So a name counts as the old
/// one only when a file has it here.
pub(crate) fn follow(
    renames: &mut PathMap<SyncPath>,
    change: &RemoteChange,
    is_here: impl Fn(&SyncPath) -> bool,
) {
    let RemoteChangeKind::Renamed { from: Some(from) } = &change.kind else {
        return;
    };
    if from.recomposed().is_some() || change.path.recomposed().is_some() {
        return;
    }
    let origin = match renames.swap_remove(from) {
        Some(origin) if is_here(&origin) || !is_here(from) => origin,
        Some(_) => from.clone(),
        // The file that is here left the name before, so this was another one.
        None if renames.values().any(|origin| origin == from) => return,
        None => from.clone(),
    };
    if origin != change.path {
        renames.insert(change.path.clone(), origin);
    }
}

impl Engine {
    /// Takes over a rename in the vault, of a file or of a folder with everything in it.
    pub(crate) fn follow_rename(&mut self, from: &VaultPath, to: &VaultPath) -> Result<()> {
        self.follow_lost(from, to)?;
        let is_own = self.unheard_renames.remove(&(to.clone(), from.clone()));
        // One by one, because the file at a new name counts as another one.
        let known: PathMap<_> = self
            .store
            .files()
            .keys()
            .chain(self.store.todos().keys())
            .chain(self.store.origins().keys())
            .filter_map(|path| Some((path.clone(), moved(path, from.as_str(), to.as_str())?)))
            .collect();
        for (old, new) in known {
            if !is_own && self.is_restricted(&old)? && !self.is_restricted(&new)? {
                self.make_way(&old, &new)?;
            }
            // The file with this name is another one now, even if it has a text that was here before.
            if !is_own && self.store.file(&new).is_some() {
                self.store
                    .update_file(&new, |record| record.is_doubtful = true)?;
            }
            let record = self.store.file(&old);
            let was_renamed = record.is_some_and(|record| record.moved_from.is_some());
            self.move_record(&old, &new)?;
            if old.as_str() != from.as_str() {
                self.follow_folder(&new, &old, from, was_renamed)?;
            }
            self.store.unmark(&new, Mark::Deleted)?;
            if self.store.file(&old).is_some() && matches!(self.place(&new), Place::Ignored) {
                self.erase_later(&old)?;
            }
            self.note_edit(&old)?;
            self.note_edit(&new)?;
        }
        let snapshot = self.vault.get()?.snapshot();
        if let Some(entry) = snapshot.entry(to) {
            let files = entry.descendants().filter(|entry| !entry.is_folder());
            let own = (!entry.is_folder()).then_some(entry);
            for path in own.into_iter().chain(files).map(|entry| entry.path()) {
                if let Some(path) = sync_path(path) {
                    self.note_edit(&path)?;
                }
            }
        }
        Ok(())
    }

    /// Looks for moves among everything that waits, because a folder can hold more files than are
    /// compared at once.
    pub(crate) fn find_waiting_moves(&mut self) -> Result<()> {
        self.find_waiting_texts()?;
        let missed = self.miss_restricted()?;
        let replaced = self.find_replaced()?;
        let access = self.access()?;
        let unclear = mem::take(&mut self.unclear);
        let snapshot = self.vault.get()?.snapshot();
        let stamp = |path: &SyncPath| match self.place(path) {
            Place::At(place) => snapshot.entry(&place)?.stamp().copied(),
            Place::Ignored | Place::Refused(_) => None,
        };
        let is_missing = |path: &SyncPath| match self.place(path) {
            Place::At(place) => matches!(self.look(&place), Local::Missing),
            Place::Ignored | Place::Refused(_) => false,
        };
        let (known, new): (Vec<_>, Vec<_>) = self
            .store
            .todos()
            .keys()
            .partition(|path| self.store.file(path).is_some());
        let mut gone = Vec::new();
        for path in known {
            if (stamp(path).is_none() || missed.contains(path))
                && is_missing(path)
                && (!self.store.has_mark(path, Mark::Deleted)? || self.is_restricted(path)?)
            {
                gone.push(path.clone());
            }
        }
        if gone.is_empty() && replaced.is_empty() {
            return self.go_on(unclear);
        }
        let sizes: Option<FxHashSet<_>> = gone
            .iter()
            .map(|path| Some(self.store.file(path)?.seen?.size))
            .collect();
        let new: Vec<_> = new
            .into_iter()
            .filter(|path| matches!(self.place(path), Place::At(_)) && access.can_write(path))
            .map(|path| (path.clone(), stamp(path).map(|stamp| stamp.size)))
            .collect();
        let has_known_size = |(path, size): &(SyncPath, Option<u64>)| {
            size.zip(sizes.as_ref())
                .is_none_or(|(size, sizes)| sizes.contains(&size))
                .then(|| path.clone())
        };
        let same_size: Vec<_> = new.iter().filter_map(has_known_size).collect();
        for path in &gone {
            self.learn_whether_sent(path)?;
        }
        self.find_moves(&gone, &same_size)?;
        let new: Vec<_> = new.into_iter().map(|(path, _)| path).collect();
        self.find_restricted_moves(&gone, &new)?;
        self.find_covered(&gone)?;
        self.go_on(unclear)?;
        gone.extend(replaced.iter().cloned());
        self.find_edited_moves(gone, new)?;
        for path in replaced {
            if self.store.file(&path).is_none() {
                self.note(&path, true)?;
            }
        }
        Ok(())
    }

    /// Finds where a restricted text went whose name got another text, with less than half of its
    /// lines. Returns those that changed on the way, which only their lines can tell.
    fn find_replaced(&mut self) -> Result<Vec<SyncPath>> {
        let access = self.access()?;
        let (known, new): (Vec<_>, Vec<_>) = self
            .store
            .todos()
            .keys()
            .cloned()
            .partition(|path| self.store.file(path).is_some());
        let is_new = |path: &SyncPath| access.can_write(path) && self.hash_at(path).is_some();
        let mut new: Vec<_> = new.into_iter().filter(is_new).collect();
        let mut replaced = Vec::new();
        for from in known {
            if new.is_empty() {
                break;
            }
            if !self.is_restricted(&from)? {
                continue;
            }
            self.learn_whether_sent(&from)?;
            let ancestor = self.store.file(&from).and_then(|record| record.ancestor);
            let here = self.hash_at(&from);
            if ancestor.is_none() || here.is_none() || here == ancestor {
                continue;
            }
            let has_other_lines = self.has_other_lines(&from)?;
            if has_other_lines == Some(false) {
                continue;
            }
            if let Some(index) = new.iter().position(|to| self.hash_at(to) == ancestor) {
                self.move_record(&from, &new.swap_remove(index))?;
                self.note(&from, true)?;
            } else if has_other_lines == Some(true) {
                self.store
                    .update_file(&from, |record| record.is_doubtful = false)?;
                replaced.push(from);
            }
        }
        Ok(replaced)
    }

    pub(crate) fn hash_at(&self, path: &SyncPath) -> Option<ContentHash> {
        match self.place(path) {
            Place::At(place) => match self.look(&place) {
                Local::File(seen) => Some(seen.hash),
                Local::Missing | Local::Blocked(_) => None,
            },
            Place::Ignored | Place::Refused(_) => None,
        }
    }

    /// Finds where a restricted text went that took the place of an open note.
    fn find_covered(&mut self, gone: &[SyncPath]) -> Result<()> {
        let mut left = Vec::new();
        for path in gone {
            if self.store.file(path).is_some() && self.is_restricted(path)? {
                left.push(path.clone());
            }
        }
        if left.is_empty() {
            return Ok(());
        }
        let known = self.store.todos().keys();
        let known = known.filter(|path| self.store.file(path).is_some());
        for to in &known.cloned().collect::<Vec<_>>() {
            if left.is_empty() {
                break;
            }
            if self.is_restricted(to)? {
                continue;
            }
            let ancestor = self.store.file(to).and_then(|record| record.ancestor);
            let here = self.hash_at(to);
            if here.is_none() || here == ancestor || self.has_other_lines(to)? == Some(false) {
                continue;
            }
            let mut found = None;
            for (index, from) in left.iter().enumerate() {
                if self.is_text_of(from, to)? {
                    found = Some(index);
                    break;
                }
            }
            if let Some(index) = found {
                let from = left.swap_remove(index);
                self.make_way(&from, to)?;
                self.move_record(&from, to)?;
                self.note(&from, true)?;
            }
        }
        Ok(())
    }

    /// Lets go of an open note whose place a restricted one took, so that their texts stay apart.
    fn make_way(&mut self, from: &SyncPath, to: &SyncPath) -> Result<()> {
        if self.store.file(from).is_some() {
            self.store.remove_file(to)?;
        }
        Ok(())
    }

    /// Compares files again that no longer wait for a restricted one.
    fn go_on(&mut self, waited: PathSet) -> Result<()> {
        for path in waited {
            if !self.unclear.contains(&path) {
                self.note(&path, true)?;
                if let Some(comments) = comments_of(&path)
                    && self.store.todos().contains_key(&comments)
                {
                    self.note(&comments, true)?;
                }
            }
        }
        Ok(())
    }

    /// Tells the server every new name. It moves the access rule of a folder with the first file that
    /// arrives by a rename, but not into a folder where it has files already, so renames go before
    /// new files.
    ///
    /// A rename that fails concerns only its file. One into a path that another file is about to
    /// leave comes after that one.
    pub(crate) fn send_renames(&mut self) -> Result<()> {
        let mut tried = PathSet::default();
        loop {
            let now = self.now();
            let waits = |path: &SyncPath| {
                let todo = self.store.todos().get(path);
                todo.is_some_and(|todo| todo.reason.is_some() && todo.due > now)
            };
            let next: Vec<_> = self
                .store
                .unsent_renames()
                .filter(|path| self.store.leaving(path).is_none())
                .filter(|path| !tried.contains(*path) && !waits(path))
                .cloned()
                .collect();
            if next.is_empty() {
                return Ok(());
            }
            // The server copies the rule of a folder only into one without files, so the files that
            // are there leave first.
            let mut next = next;
            next.sort_by_key(|path| self.leaves_rule(path));
            for path in next {
                self.check_halt()?;
                self.send_rename(&path)?;
                tried.insert(path);
            }
        }
    }

    /// A file that was sent without an answer has one of two texts on the server, and only the one
    /// that is there tells where the file went.
    fn learn_whether_sent(&mut self, path: &SyncPath) -> Result<()> {
        let is_unsure = self
            .store
            .file(path)
            .is_some_and(|record| record.sent.is_some() && record.moved_from.is_none());
        if is_unsure {
            let remote = self.info(path)?.filter(is_live);
            self.update_record(path, None, remote.as_ref())?;
        }
        Ok(())
    }

    /// Finds files that disappeared at one path and appeared at another with the same content.
    pub(crate) fn find_moves(&mut self, gone: &[SyncPath], changed: &[SyncPath]) -> Result<()> {
        let mut by_content: FxHashMap<ContentHash, SyncPath> = FxHashMap::default();
        for path in gone {
            let is_restricted = self.is_restricted(path)?;
            if let Some(record) = self.store.file(path)
                && let Some(content) = record.ancestor.or(record.sent.filter(|_| is_restricted))
                && (record.is_certain() || is_restricted)
                && (is_restricted || !self.store.has_mark(path, Mark::Deleted)?)
            {
                by_content.insert(content, path.clone());
            }
        }
        if by_content.is_empty() {
            return Ok(());
        }
        for path in changed {
            if self.store.file(path).is_some() {
                continue;
            }
            let Place::At(place) = self.place(path) else {
                continue;
            };
            if let Local::File(seen) = self.look(&place)
                && seen.size > 0
                && let Some(from) = by_content.remove(&seen.hash)
            {
                self.move_record(&from, path)?;
            }
        }
        Ok(())
    }

    /// Lets the record of a file follow a rename in the vault. The server hears of it later.
    pub(crate) fn move_record(&mut self, from: &SyncPath, to: &SyncPath) -> Result<()> {
        let is_syncing = matches!(self.place(to), Place::At(_)) && !self.store.is_held(to);
        let Some(record) = self.store.file(from) else {
            return self.move_origin(from, to);
        };
        if self.store.file(to).is_some() || !is_syncing {
            return Ok(());
        }
        if record.version.is_none() && record.moved_from.is_none() && record.ancestor.is_none() {
            return self.move_origin(from, to);
        }
        let mut renames = self.store.renames().iter();
        let renamed = renames.find(|(_, old)| *old == from && record.moved_from.is_none());
        let renamed = renamed.map(|(to, _)| to.clone());
        let mut record = record.clone();
        let server_path = match (&renamed, record.moved_from.take()) {
            (Some(renamed), _) => {
                record.version = None;
                renamed.clone()
            }
            (None, moved_from) => moved_from.unwrap_or_else(|| from.clone()),
        };
        record.moved_from = (server_path != *to).then_some(server_path);
        self.store
            .exchange_files(vec![(from.clone(), None), (to.clone(), Some(record))])?;
        if let Some(renamed) = renamed {
            self.store.finish_learned_rename(&renamed)?;
            self.part_from(to, from)?;
        }
        self.move_live(from, to)?;
        self.move_origin(from, to)
    }

    /// Puts off a file whose path on the server still belongs to a renamed one.
    pub(crate) fn waits_for_rename(&mut self, path: &SyncPath) -> Result<bool> {
        let Some(renamed) = self.store.leaving(path).cloned() else {
            return Ok(false);
        };
        if !self.store.todos().contains_key(&renamed) {
            self.note(&renamed, false)?;
        }
        let now = self.now();
        let todo = self.store.todos().get(path);
        if todo.is_some_and(|todo| todo.reason.is_some() && todo.due > now) {
            return Ok(true);
        }
        let renamed = self.store.todos().get(&renamed);
        let outcome = match renamed.is_some_and(|todo| todo.reason.is_some()) {
            true if self.store.file(path).is_none() => Outcome::Done,
            true => Outcome::Later(NAME_IN_USE.into()),
            false => Outcome::Again,
        };
        self.finish(path, outcome)?;
        Ok(true)
    }

    /// Whether the file here goes by another name on the server, and that is still to be repeated.
    /// Meanwhile another file can have this name there.
    pub(crate) fn is_renamed_there(&self, path: &SyncPath) -> bool {
        self.store.renames().iter().any(|(to, from)| {
            from == path
                && self.can_move(from, to)
                && self.store.todos().contains_key(to)
                && matches!(self.place(to), Place::At(_))
        })
    }

    /// Whether that name cannot be repeated here, because no file can have it on this device. Until
    /// somebody changes it, the old one here can belong to another file there.
    pub(crate) fn has_name_that_cannot_be_here(&self, path: &SyncPath) -> bool {
        self.store.renames().iter().any(|(to, from)| {
            let todo = self.store.todos().get(to);
            from == path
                && self.can_move(from, to)
                && todo.is_some_and(|todo| {
                    todo.reason.is_some() || matches!(self.place(to), Place::Refused(_))
                })
        })
    }

    /// Whether this device has a file that has the path on the server, as far as it knows.
    pub(crate) fn has_record_of(&self, server_path: &SyncPath) -> bool {
        let record = self.store.file(server_path);
        record.is_some_and(|record| record.moved_from.is_none())
            || self.store.leaving(server_path).is_some()
    }

    /// When both this device and another one renamed a file, the name from here goes to where the
    /// file is now.
    pub(crate) fn follow_renamed_there(&mut self, renames: &mut PathMap<SyncPath>) -> Result<()> {
        let both: Vec<_> = renames
            .iter()
            .filter_map(|(to, from)| {
                let path = self.store.leaving(from)?;
                Some((to.clone(), from.clone(), path.clone()))
            })
            .collect();
        for (to, from, path) in both {
            renames.swap_remove(&to);
            self.part_from(&path, &from)?;
            self.leave_from(&path, &to)?;
        }
        Ok(())
    }

    /// The versions of each path count on their own, so the one from before says nothing about it.
    fn leave_from(&mut self, path: &SyncPath, server_path: &SyncPath) -> Result<()> {
        let is_there = path == server_path;
        self.store.update_file(path, |record| {
            record.moved_from = (!is_there).then(|| server_path.clone());
            record.version = None;
        })?;
        self.note(path, true)
    }

    fn can_move(&self, from: &SyncPath, to: &SyncPath) -> bool {
        let is_settled = |record: &FileRecord| record.moved_from.is_none() && !record.is_doubtful;
        self.store.file(to).is_none() && self.store.file(from).is_some_and(is_settled)
    }

    /// Repeats a rename from here on the server. Returns whether the file can go on now.
    pub(crate) fn send_rename(&mut self, path: &SyncPath) -> Result<bool> {
        let Some(from) = self
            .store
            .file(path)
            .and_then(|record| record.moved_from.clone())
        else {
            return Ok(true);
        };
        if self.store.detours().contains_key(&from) {
            self.again(path)?;
            return Ok(false);
        }
        if !is_way(&from)
            && let Some(outcome) = self.must_stay(&from, path)?
        {
            self.finish(path, outcome)?;
            return Ok(false);
        }
        let access = self.access()?;
        if !access.can_read(&from) {
            return self.lose_renamed(path, &from);
        }
        if !access.can_write(path) || !access.can_write(&from) {
            self.part_from(path, &from)?;
            self.undo_rename(path, &from)?;
            return Ok(true);
        }
        if is_way(&from) {
            self.carrying.clear();
            let overview = self.overview.as_ref();
            let is_manager = overview.is_some_and(|overview| overview.role.is_manager());
            if is_manager && self.would_open(&from, path) {
                self.finish(path, Outcome::Later(OPENS.into()))?;
                return Ok(false);
            }
        } else if self.opens_versions(&from, path)? {
            self.store.mark(&from, Mark::Deleted)?;
            self.undo_rename(path, &from)?;
            return Ok(true);
        }
        let renamed = match is_way(&from) || self.is_still_there(path, &from)? {
            true => self.files.rename(&from, path, None),
            false => Err(ServerError::NotFound),
        };
        let version = match renamed {
            Ok(renamed) => renamed.version,
            Err(ServerError::NotFound) => match self.info(path)? {
                Some(file) if is_live(&file) && self.has_come_from(path, &file)? => file.version,
                _ if is_way(&from) => {
                    self.finish(path, Outcome::Later(ServerError::NotFound.to_string()))?;
                    return Ok(false);
                }
                _ => return self.look_elsewhere(path, &from),
            },
            Err(ServerError::VersionConflict | ServerError::Rejected(_)) => {
                if self.store.leaving(path).is_some() {
                    self.again(path)?;
                    return Ok(false);
                }
                if is_way(&from) {
                    self.finish(path, Outcome::Later(TAKEN.into()))?;
                    return Ok(false);
                }
                if !self.can_join(path, &from)? {
                    self.finish(path, Outcome::Later(TAKEN.into()))?;
                    return Ok(false);
                }
                self.part_from(path, &from)?;
                self.undo_rename(path, &from)?;
                return Ok(true);
            }
            Err(ServerError::NoAccess(_)) => {
                self.forget_access();
                if !self.access()?.can_read(&from) {
                    return self.lose_renamed(path, &from);
                }
                self.part_from(path, &from)?;
                self.undo_rename(path, &from)?;
                return Ok(true);
            }
            Err(error) => {
                let outcome = self.outcome_of(error)?;
                self.finish(path, outcome)?;
                return Ok(false);
            }
        };
        if !self.carrying.is_empty() {
            self.carried.extend(self.carrying.drain(..));
            self.forget_access();
        }
        if self.is_restricted_itself(&from) {
            self.forget_access();
        }
        // Another device may have changed the file at its old path, and each path counts its own
        // versions, so only the server knows what is there now.
        self.note(path, true)?;
        self.store.update_file(path, |record| {
            record.moved_from = None;
            record.version = Some(version);
        })?;
        self.tell_left_rules(&from, path)?;
        self.log(ActivityKind::RenamedThere, path.as_str(), from.as_str())?;
        self.note(&from, true)?;
        if note_of(path).is_none() {
            self.look_at_config_soon();
        }
        Ok(true)
    }

    /// Another file can have the old name on the server by now.
    fn is_still_there(&mut self, path: &SyncPath, from: &SyncPath) -> Result<bool> {
        match self.info(from) {
            Ok(Some(there)) if is_erased(&there) => Ok(true),
            Ok(Some(there)) if is_live(&there) => self.is_same_file(path, &there),
            Ok(_) => Ok(false),
            Err(ServerError::NoAccess(_)) => Ok(true),
            Err(error) => Err(error.into()),
        }
    }

    /// Finds out where a file went that another device renamed or deleted. Returns whether the file
    /// here can go on now, as a new one.
    fn look_elsewhere(&mut self, path: &SyncPath, from: &SyncPath) -> Result<bool> {
        let renames = self.follow_changes()?;
        if let Some((to, _)) = renames.iter().find(|(_, old)| *old == from) {
            self.part_from(path, from)?;
            self.leave_from(path, to)?;
            self.again(path)?;
            return Ok(false);
        }
        self.forget_access();
        self.access()?;
        self.part_from(path, from)?;
        self.store.remove_file(path)?;
        self.note(from, true)?;
        Ok(true)
    }

    /// Keeps a file that the person lost and renamed here from being sent as a new one. Returns
    /// whether the file can go on now.
    fn lose_renamed(&mut self, path: &SyncPath, from: &SyncPath) -> Result<bool> {
        let content = self.store.file(path).and_then(|record| record.ancestor);
        self.store.lose(from, content)?;
        self.store.lose(path, content)?;
        if matches!(self.place(path), Place::At(place) if !place.is_config()) {
            self.note(path, true)?;
            return Ok(false);
        }
        self.undo_rename(path, from)?;
        Ok(true)
    }

    /// Whether the file on the server is the one that was renamed here to `path`, because an earlier
    /// try arrived. Otherwise another device made a file with that name.
    pub(crate) fn has_come_from(&self, path: &SyncPath, there: &RemoteFile) -> Result<bool> {
        let Some(ancestor) = self.store.file(path).and_then(|record| record.ancestor) else {
            return Ok(false);
        };
        Ok(there.checksum == Some(ancestor)
            || self
                .version_where(path, |version| version.checksum == Some(ancestor))?
                .is_some())
    }

    /// Treats a rename as a deletion and a new file.
    fn undo_rename(&mut self, path: &SyncPath, from: &SyncPath) -> Result<()> {
        if let Some(record) = self.store.file(path).cloned()
            && self.store.file(from).is_none()
        {
            let record = FileRecord {
                moved_from: None,
                seen: None,
                ..record
            };
            self.store
                .exchange_files(vec![(path.clone(), None), (from.clone(), Some(record))])?;
        } else {
            self.store.remove_file(path)?;
        }
        self.note(from, true)
    }

    /// Repeats a rename from another device in the vault, unless something is in the way. Returns
    /// what else to do when this device cannot store the new name.
    pub(crate) fn take_rename(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
        remote: Option<&RemoteFile>,
    ) -> Result<Option<Outcome>> {
        let Some(from) = self.store.renames().get(path).cloned() else {
            return Ok(None);
        };
        let refused = match self.repeat_rename(&from, path, place, remote) {
            // Stops the round if it can work later.
            Err(Error::Server(error)) => {
                self.outcome_of(error)?;
                None
            }
            repeated => repeated?,
        };
        // Not before, so that a failure on the way there does not leave the file with the old name
        // to another one that has it on the server by now.
        if refused.is_none() {
            self.store.finish_learned_rename(path)?;
        }
        Ok(refused)
    }

    fn repeat_rename(
        &mut self,
        from: &SyncPath,
        path: &SyncPath,
        place: &VaultPath,
        remote: Option<&RemoteFile>,
    ) -> Result<Option<Outcome>> {
        let Place::At(old_place) = self.place(from) else {
            return Ok(None);
        };
        if !self.can_move(from, path)
            || !matches!(self.look(&old_place), Local::File(_))
            || !self.has_come_along(from, &old_place, remote)?
            || self.is_replaced(from, &old_place, path)?
        {
            return Ok(None);
        }
        self.store.plan_rename(from, path)?;
        self.names_before.insert(place.clone(), old_place.clone());
        self.now();
        let renamed = self.vault.get()?.rename(&old_place, place);
        self.now();
        let mut refused = None;
        match renamed {
            Ok(_) => {
                self.unheard_renames
                    .insert((place.clone(), old_place.clone()));
                self.keep_rename(from, path, remote)?;
                // Another file may have the old name by now.
                self.note(from, true)?;
                self.report_config(&old_place)?;
                self.report_config(place)?;
                self.remove_emptied_folders(&old_place)?;
                self.log(ActivityKind::RenamedHere, path.as_str(), from.as_str())?;
            }
            Err(VaultError::AlreadyExists(_) | VaultError::NotFound(_)) => {}
            Err(error) => refused = Some(Outcome::Later(error.to_string())),
        }
        self.store.forget_rename(path)?;
        Ok(refused)
    }

    /// Whether the file here is the one that got another name, although a new file may have the old
    /// name by now.
    fn has_come_along(
        &self,
        from: &SyncPath,
        old_place: &VaultPath,
        renamed: Option<&RemoteFile>,
    ) -> Result<bool> {
        let Some(new) = self.info(from)?.filter(is_live) else {
            return Ok(true);
        };
        if let Some(ancestor) = self.store.file(from).and_then(|record| record.ancestor)
            && self.is_another_there(from, ancestor)?
        {
            return Ok(true);
        }
        let Some(renamed) = renamed.filter(|_| is_mergeable(from.as_str())) else {
            return Ok(false);
        };
        let Ok(here) = self.vault.read_bytes(old_place) else {
            return Ok(false);
        };
        let likeness = |file: &RemoteFile| -> Result<usize> {
            let there = self.files.download(&file.path, Some(file.version))?;
            Ok(Pieces::of(&here.bytes).shared_with(&Pieces::of(&there.bytes)))
        };
        Ok(likeness(renamed)? > likeness(&new)?)
    }

    fn keep_rename(
        &mut self,
        from: &SyncPath,
        to: &SyncPath,
        remote: Option<&RemoteFile>,
    ) -> Result<()> {
        let Some(record) = self.store.file(from).cloned() else {
            return Ok(());
        };
        let version = remote
            .filter(|remote| remote.checksum == record.ancestor)
            .map(|remote| remote.version);
        let record = FileRecord { version, ..record };
        self.move_live(from, to)?;
        // Everyone connects again under the new name, and the file may lack what was written last.
        if let Some(live) = self.live.get_mut(to) {
            live.wait();
        }
        self.store
            .exchange_files(vec![(from.clone(), None), (to.clone(), Some(record))])?;
        self.move_origin(from, to)?;
        self.part_from(to, from)
    }

    /// Finishes the renames in the vault that a crash interrupted.
    pub(crate) fn recover_renames(&mut self) -> Result<()> {
        for (to, from) in self.store.planned_renames()? {
            if let (Place::At(new), Place::At(old)) = (self.place(&to), self.place(&from))
                && matches!(self.look(&old), Local::Missing)
                && matches!(self.look(&new), Local::File(_))
                && self.store.file(&to).is_none()
            {
                self.keep_rename(&from, &to, None)?;
            }
            self.note(&from, true)?;
            self.note(&to, true)?;
            self.store.forget_rename(&to)?;
        }
        Ok(())
    }
}
