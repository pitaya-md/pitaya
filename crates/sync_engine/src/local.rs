//! The files on disk, as the engine sees them.

use language::tr;
use std::time::UNIX_EPOCH;

use sync::{ContentHash, SyncPath};
use vault::{
    Change, Entry, Error as VaultError, FileStamp, Origin, Revision, Snapshot, VaultEvent,
    VaultPath,
};

use crate::{
    Engine, Error,
    error::Result,
    store::{Mark, Seen},
};

const COMMENTS: &str = ".pitaya/comments";

/// Where a file belongs on this device.
pub(crate) enum Place {
    At(VaultPath),
    /// It does not sync here.
    Ignored,
    /// This device cannot store it, for the given reason.
    Refused(String),
}

pub(crate) enum Local {
    Missing,
    File(Seen),
    /// Something is there that must be neither read as a deletion nor overwritten.
    Blocked(String),
}

pub(crate) fn hash_of(revision: Revision) -> Option<ContentHash> {
    revision.to_string().parse().ok()
}

pub(crate) fn revision_of(bytes: &[u8]) -> Revision {
    Revision::of(bytes)
}

pub(crate) fn sync_path(path: &VaultPath) -> Option<SyncPath> {
    path.as_str().parse().ok()
}

fn modified(stamp: &FileStamp) -> i64 {
    let since = stamp
        .modified
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_nanos()).unwrap_or(i64::MAX)
}

pub(crate) fn seen(content: &[u8], stamp: &FileStamp) -> Seen {
    Seen {
        hash: ContentHash::of(content),
        modified: modified(stamp),
        size: stamp.size,
    }
}

/// Where the comments of a note are.
pub(crate) fn comments_of(path: &SyncPath) -> Option<SyncPath> {
    let is_note = !path.as_str().starts_with(".pitaya/");
    let comments = is_note.then(|| format!("{COMMENTS}/{path}.json"))?;
    comments.parse().ok()
}

/// The note with the comments at `path`.
pub(crate) fn note_of(path: &SyncPath) -> Option<SyncPath> {
    let note = path.as_str().strip_prefix(COMMENTS)?.strip_prefix('/')?;
    note.strip_suffix(".json")?.parse().ok()
}

/// The note that decides who reads the file: the one that comments belong to, or the file itself.
pub(crate) fn notes_place(path: &SyncPath) -> SyncPath {
    note_of(path).unwrap_or_else(|| path.clone())
}

/// Everything that a rename to `to` moved, for `SyncPreferences::follow_move`.
pub fn moved_entries(files: &Snapshot, to: &VaultPath) -> Vec<(String, bool)> {
    let Some(entry) = files.entry(to) else {
        return Vec::new();
    };
    let below = entry.descendants();
    let all = std::iter::once(entry).chain(below).filter_map(|entry| {
        let rest = entry.path().as_str().strip_prefix(to.as_str())?;
        Some((rest.to_owned(), entry.is_folder()))
    });
    all.collect()
}

impl Engine {
    pub(crate) fn place(&self, path: &SyncPath) -> Place {
        if self.rules.ignores_file(path.as_str()) {
            return Place::Ignored;
        }
        match VaultPath::parse(path.as_str()) {
            Ok(place) if place.as_str() != path.as_str() => {
                Place::Refused(tr!("this device spells the name in another way").into())
            }
            Ok(place) if !place.is_followed() => Place::Ignored,
            Ok(place) => Place::At(place),
            Err(error) => Place::Refused(error.to_string()),
        }
    }

    pub(crate) fn look(&self, place: &VaultPath) -> Local {
        match self.vault.read_bytes(place) {
            Ok(blob) if blob.path == *place => Local::File(seen(&blob.bytes, &blob.stamp)),
            Ok(_) | Err(VaultError::NotFound(_) | VaultError::IsFolder(_)) => Local::Missing,
            Err(error) => Local::Blocked(error.to_string()),
        }
    }

    /// The vault tells nothing about the end of a file or a text that it never saw, such as one that
    /// another program deletes or takes back a moment after it made it, nor about a file that leaves
    /// and comes back as it was.
    pub(crate) fn show_to_vault(&self, place: &VaultPath, seen: Option<Seen>) -> Result<()> {
        if place.is_config() {
            return Ok(());
        }
        let snapshot = self.vault.get()?.snapshot();
        let known = snapshot.entry(place).map(|entry| entry.stamp());
        let outdated = match (known, seen) {
            (None, Some(_)) => place.parent(),
            (Some(Some(_)), None) => Some(place.clone()),
            (Some(Some(stamp)), Some(seen))
                if (modified(stamp), stamp.size) != (seen.modified, seen.size) =>
            {
                Some(place.clone())
            }
            _ => None,
        };
        if let Some(outdated) = outdated {
            self.vault.get()?.refresh(&outdated)?;
        }
        Ok(())
    }

    /// Fails when the folder of the vault is gone or holds something else, because then missing
    /// files are no deletions.
    pub(crate) fn check_vault(&mut self) -> Result<()> {
        match self.vault.get()?.info() {
            Ok(info) if info.id == self.vault_id => Ok(()),
            _ => {
                self.needs_scan = true;
                Err(Error::VaultLost)
            }
        }
    }

    /// Notes what changed on disk since the last look at each file.
    pub(crate) fn scan(&mut self) -> Result<()> {
        let snapshot = self.vault.get()?.snapshot();
        let mut changed = Vec::new();
        let mut present = sync::PathSet::default();
        let entries = snapshot
            .entries()
            .filter_map(|entry| Some((entry.path().clone(), *entry.stamp()?)));
        for (place, stamp) in entries.chain(self.config_files()?) {
            let Some(path) = sync_path(&place) else {
                continue;
            };
            if self.rules.ignores_file(path.as_str()) || !place.is_followed() {
                continue;
            }
            if self.store.file(&path).is_none()
                && !place.is_config()
                && self.heard.entry(&place).is_none()
            {
                continue;
            }
            let is_same = self.store.file(&path).is_some_and(|record| {
                let settled = record.ancestor.filter(|_| {
                    record.sent.is_none() && record.moved_from.is_none() && !record.is_doubtful
                });
                record.seen.is_some_and(|seen| {
                    (seen.modified, seen.size) == (modified(&stamp), stamp.size)
                        && (Some(seen.hash) == settled || Some(seen.hash) == record.conflict)
                })
            });
            if !is_same {
                changed.push(path.clone());
            }
            present.insert(path);
        }
        let gone: Vec<_> = self
            .store
            .files()
            .keys()
            .filter(|path| !present.contains(*path) && !self.rules.ignores_file(path.as_str()))
            .cloned()
            .collect();
        if !gone.is_empty() {
            self.find_moves(&gone, &changed)?;
        }
        for path in changed.iter().chain(&gone) {
            self.note(path, false)?;
        }
        self.needs_scan = false;
        self.schedule_config_look();
        Ok(())
    }

    /// Settings that the app writes itself are not reported as changes.
    pub(crate) fn look_at_config(&mut self) -> Result<()> {
        let mut present = sync::PathSet::default();
        for (place, stamp) in self.config_files()? {
            let Some(path) = sync_path(&place) else {
                continue;
            };
            if self.rules.ignores_file(path.as_str()) {
                continue;
            }
            let known = self.store.file(&path).and_then(|record| record.seen);
            if known.map(|seen| (seen.modified, seen.size)) != Some((modified(&stamp), stamp.size))
                && !self.is_put_off_with_note(&path)
            {
                self.note(&path, false)?;
            }
            present.insert(path);
        }
        let gone: Vec<_> = self
            .store
            .files()
            .keys()
            .filter(|path| {
                path.as_str().starts_with(".pitaya/")
                    && !present.contains(*path)
                    && !self.rules.ignores_file(path.as_str())
            })
            .cloned()
            .collect();
        for path in gone {
            self.note(&path, false)?;
        }
        self.schedule_config_look();
        Ok(())
    }

    fn config_files(&self) -> Result<Vec<(VaultPath, FileStamp)>> {
        let mut files = Vec::new();
        for path in self.rules.config_files() {
            if let Ok(place) = VaultPath::parse(path)
                && let Ok(blob) = self.vault.read_bytes(&place)
            {
                files.push((place, blob.stamp));
            }
        }
        if let Ok(comments) = VaultPath::parse(COMMENTS) {
            files.extend(self.vault.get()?.config_files(&comments)?);
        }
        Ok(files)
    }

    /// Takes one event of the vault. Give it every event, in order.
    pub fn vault_changed(&mut self, event: &VaultEvent) {
        if let Err(error) = self.take_event(event) {
            log::warn!("looking at every file again, because a change was missed: {error}");
            self.needs_scan = true;
        }
    }

    fn take_event(&mut self, event: &VaultEvent) -> Result<()> {
        match event {
            VaultEvent::Changed {
                changes,
                origin,
                snapshot,
            } => {
                self.heard = snapshot.clone();
                for change in changes {
                    self.take_change(change, *origin)?;
                }
                let is_tree = |change: &Change| !matches!(change, Change::Modified { .. });
                if changes.iter().any(is_tree) {
                    self.outdate_unsynced();
                }
                let is_arrival = |change: &Change| match change {
                    Change::Added(entry) => !entry.is_folder() && self.is_unsynced(entry.path()),
                    _ => false,
                };
                if changes.iter().any(is_arrival) {
                    self.learn_unsynced()?;
                }
            }
            VaultEvent::Replaced {
                note,
                revision,
                bytes,
            } => {
                if let Some(path) = sync_path(note)
                    && let Some(ancestor) = self.store.file(&path).and_then(|file| file.ancestor)
                    && hash_of(*revision) == Some(ancestor)
                {
                    self.keep_start(&path, ancestor, bytes)?;
                    self.note_edit(&path)?;
                }
            }
            VaultEvent::ConfigChanged(_) => self.look_at_config_soon(),
            VaultEvent::Skipped(_) => {}
            VaultEvent::RootLost => self.needs_scan = true,
        }
        Ok(())
    }

    fn take_change(&mut self, change: &Change, origin: Origin) -> Result<()> {
        let is_file = |entry: &Entry| !entry.is_folder();
        match change {
            Change::Renamed { from, to } => {
                self.follow_excluded(from, to)?;
                self.follow_rename(from, to)
            }
            Change::Modified { entry, revision } if is_file(entry) => {
                let Some(path) = sync_path(entry.path()) else {
                    return Ok(());
                };
                self.hear_file(&path, entry.path())?;
                let written = revision.and_then(hash_of);
                let is_own = origin == Origin::Local
                    && written.is_some()
                    && self
                        .store
                        .file(&path)
                        .is_some_and(|record| record.conflict.or(record.ancestor) == written);
                if is_own {
                    return Ok(());
                }
                self.note_edit(&path)
            }
            Change::Added(entry) if is_file(entry) => match sync_path(entry.path()) {
                Some(path) => {
                    self.store.unmark(&path, Mark::Deleted)?;
                    self.note_edit(&path)
                }
                None => Ok(()),
            },
            Change::Removed(entry) if is_file(entry) => {
                let Some(path) = sync_path(entry.path()) else {
                    return Ok(());
                };
                if origin == Origin::Local && self.store.file(&path).is_some() {
                    self.store.unmark(&path, Mark::Erase)?;
                    self.store.mark(&path, Mark::Deleted)?;
                }
                self.release_starts(Some(&path))?;
                self.note_edit(&path)
            }
            Change::Added(_) | Change::Removed(_) | Change::Modified { .. } => Ok(()),
        }
    }
}
