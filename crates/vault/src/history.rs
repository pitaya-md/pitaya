//! Earlier texts of the notes, in `.pitaya/history`, in the format of the TypeScript apps.
//!
//! Every note has a folder with a file per version. `index.json` says which note a folder belongs
//! to. Another app may write a stale index over ours, so nothing depends on it alone: the id of a
//! folder is the hash of the note's first path, and a folder whose note moved says so in its
//! `note.json`.

mod index;
mod retention;
#[cfg(test)]
mod tests;

use std::{
    fs, io,
    path::{Path, PathBuf},
    str,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    Error, Result, Vault, create_config_folder, lookup,
    note::{Revision, decode},
    path::{PathKey, VaultPath},
    staging::rename_exclusive,
};
use index::{HistoryId, NOTE_FILE};
use retention::{MOST_BYTES, expired};

/// How long nothing more is kept after a version of what a person types.
const TYPING_INTERVAL: Duration = Duration::from_secs(5 * 60);
const HASH_DIGITS: usize = 16;

#[derive(Default)]
pub(crate) struct History {
    /// Held for each change below `.pitaya/history`.
    turn: Mutex<()>,
    /// When a version was last kept while a person typed, so that most saves ask no file.
    typed: Mutex<FxHashMap<PathKey, SystemTime>>,
}

/// What replaced a text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VersionReason {
    /// A person types. Of these texts only one in five minutes is kept.
    Edit,
    /// Anything else that writes notes: sync, plugins, changes of many notes, other programs.
    External,
    /// A person brought an earlier version back.
    Restore,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VersionId(String);

/// The start of a hash of a text, enough to see that two versions of a note are the same.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VersionHash(String);

/// A text that a note had until `saved`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteVersion {
    pub id: VersionId,
    pub saved: SystemTime,
    pub reason: VersionReason,
    pub size: u64,
    pub hash: VersionHash,
}

impl VersionReason {
    fn name(self) -> &'static str {
        match self {
            Self::Edit => "edit",
            Self::External => "external",
            Self::Restore => "restore",
        }
    }
}

impl VersionId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl VersionHash {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `None` when `hash` is not the hexadecimal hash of a text.
    pub fn parse(hash: &str) -> Option<Self> {
        let start = hash.get(..HASH_DIGITS)?;
        start
            .bytes()
            .all(|digit| digit.is_ascii_hexdigit())
            .then(|| Self(start.to_ascii_lowercase()))
    }
}

impl From<Revision> for VersionHash {
    fn from(revision: Revision) -> Self {
        Self(revision.to_string().chars().take(HASH_DIGITS).collect())
    }
}

impl NoteVersion {
    fn new(saved: SystemTime, reason: VersionReason, hash: VersionHash, size: u64) -> Self {
        let time = milliseconds(saved);
        let id = VersionId(format!("{time}-{}-{}.txt", reason.name(), hash.0));
        Self {
            id,
            saved,
            reason,
            size,
            hash,
        }
    }

    fn parse(file_name: &str, size: u64) -> Option<Self> {
        let mut parts = file_name.strip_suffix(".txt")?.splitn(3, '-');
        let saved = Duration::from_millis(parts.next()?.parse().ok()?);
        let reason = match parts.next()? {
            "edit" => VersionReason::Edit,
            "external" => VersionReason::External,
            "restore" => VersionReason::Restore,
            _ => return None,
        };
        Some(Self {
            id: VersionId(file_name.to_owned()),
            saved: UNIX_EPOCH.checked_add(saved)?,
            reason,
            size,
            hash: VersionHash::parse(parts.next()?)?,
        })
    }
}

impl Vault {
    /// The earlier texts of a note, the latest first.
    pub fn versions(&self, note: &VaultPath) -> Result<Vec<NoteVersion>> {
        let _turn = self.inner.history.turn.lock();
        let index = self.history_index()?;
        let Some(id) = self.history_of(note, &index)? else {
            return Ok(Vec::new());
        };
        let folder = self.history_folder(&id)?;
        let mut versions = read_versions(&folder).map_err(|error| Error::io(&folder, error))?;
        versions.reverse();
        Ok(versions)
    }

    pub fn read_version(&self, note: &VaultPath, version: &VersionId) -> Result<String> {
        let _turn = self.inner.history.turn.lock();
        let index = self.history_index()?;
        let id = self.history_of(note, &index)?;
        let id = id.ok_or_else(|| Error::NotFound(note.clone()))?;
        let location = self.history_folder(&id)?.join(&version.0);
        let bytes = lookup::read(&location).map_err(|error| Error::at(note, &location, error))?;
        let text = decode(bytes).map_err(|_| Error::NotUtf8(note.clone()))?;
        Ok(text.to_string())
    }

    /// Keeps a text that the note does not have any more, or will not have in a moment. Does
    /// nothing when it is the last one that was kept.
    pub fn keep_version(&self, note: &VaultPath, text: &str, reason: VersionReason) -> Result<()> {
        self.keep(note, text.as_bytes(), Revision::of(text.as_bytes()), reason)
    }

    /// Keeps what a write is about to replace. A failure here never stops the write.
    pub(crate) fn keep_replaced(
        &self,
        note: &VaultPath,
        bytes: &[u8],
        revision: Revision,
        reason: VersionReason,
    ) {
        if let Err(error) = self.keep(note, bytes, revision, reason) {
            log::warn!("no version of {note} was kept: {error}");
        }
    }

    fn keep(
        &self,
        note: &VaultPath,
        bytes: &[u8],
        revision: Revision,
        reason: VersionReason,
    ) -> Result<()> {
        let history = &self.inner.history;
        if !note.is_markdown() || note.is_config() {
            return Ok(());
        }
        let is_typing = reason == VersionReason::Edit;
        let key = self.inner.key(note);
        let now = SystemTime::now();
        let is_recent = |saved: SystemTime| {
            let age = now.duration_since(saved);
            age.is_ok_and(|age| age < TYPING_INTERVAL)
        };
        if is_typing
            && history
                .typed
                .lock()
                .get(&key)
                .copied()
                .is_some_and(is_recent)
        {
            return Ok(());
        }
        if str::from_utf8(bytes).map_or(true, |text| text.trim().is_empty()) {
            return Ok(());
        }

        let _turn = history.turn.lock();
        let index = self.history_index()?;
        let id = match self.history_of(note, &index)? {
            Some(id) => id,
            None => self.start_history(note, &index, now)?,
        };
        let folder = self.history_folder(&id)?;
        let failed = |error| Error::io(&folder, error);
        let mut versions = read_versions(&folder).map_err(failed)?;
        if is_typing {
            let mut typed = versions.iter().rev();
            let last = typed.find(|version| version.reason == VersionReason::Edit);
            let last = last
                .map(|version| version.saved)
                .filter(|saved| is_recent(*saved));
            history.typed.lock().insert(key, last.unwrap_or(now));
            if last.is_some() {
                return Ok(());
            }
        }
        let hash = VersionHash::from(revision);
        let latest = versions.last();
        if latest.is_some_and(|latest| latest.hash == hash) {
            return Ok(());
        }
        let after_latest = latest.map(|latest| latest.saved + Duration::from_millis(1));
        let saved = after_latest.map_or(now, |earliest| earliest.max(now));
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let version = NoteVersion::new(saved, reason, hash, size);
        let staged = self.inner.staging.new_file(bytes).map_err(failed)?;
        create_config_folder(&folder).map_err(failed)?;
        staged.place(&folder.join(&version.id.0)).map_err(failed)?;
        versions.push(version);
        for version in expired(&versions, now) {
            remove_file(&folder.join(&version.id.0)).map_err(failed)?;
        }
        Ok(())
    }

    /// Lets the versions of what was at or below `from` follow to `to`. `notes` are the notes that
    /// were there.
    pub(crate) fn move_history(&self, from: &VaultPath, to: &VaultPath, notes: &[VaultPath]) {
        if let Err(error) = self.try_move_history(from, to, notes) {
            log::warn!("the versions of {from} did not follow to {to}: {error}");
        }
    }

    fn try_move_history(
        &self,
        from: &VaultPath,
        to: &VaultPath,
        notes: &[VaultPath],
    ) -> Result<()> {
        let _turn = self.inner.history.turn.lock();
        let index = self.history_index()?;
        let moved = self.histories_within(from, notes, &index)?;
        self.forget_typing(from);
        self.forget_typing(to);
        if moved.is_empty() {
            return Ok(());
        }
        let depth = from.components().count();
        let moved: Vec<_> = moved
            .into_iter()
            .map(|(old, id)| {
                let below = old.components().skip(depth);
                let new = below.fold(to.clone(), |path, name| path.child(name));
                (old, new, id)
            })
            .collect();
        for (_, new, id) in &moved {
            self.write_note_file(id, new)?;
        }
        let replaced = self.update_history_index(|notes| {
            let mut replaced = Vec::new();
            for (old, _, _) in &moved {
                notes.remove(old.as_str());
            }
            for (_, new, id) in &moved {
                let other = notes.insert(new.as_str().to_owned(), id.clone());
                replaced.extend(other.filter(|other| other != id).map(|other| (other, id)));
            }
            replaced
        })?;
        for (other, id) in replaced {
            self.merge_histories(&other, id)?;
        }
        Ok(())
    }

    /// Deletes the versions of what was at or below `path`.
    pub(crate) fn forget_history(&self, path: &VaultPath, notes: &[VaultPath]) -> Result<()> {
        let _turn = self.inner.history.turn.lock();
        let index = self.history_index()?;
        let forgotten = self.histories_within(path, notes, &index)?;
        self.forget_typing(path);
        if forgotten.is_empty() {
            return Ok(());
        }
        for (_, id) in &forgotten {
            let folder = self.history_folder(id)?;
            match fs::remove_dir_all(&folder) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    return Err(Error::io(&folder, error));
                }
                _ => {}
            }
        }
        self.update_history_index(|notes| {
            for (path, _) in &forgotten {
                notes.remove(path.as_str());
            }
        })
    }

    /// Deletes versions that are too old, brings `index.json` in line with the folders, and keeps
    /// the whole history below its largest size. Reads every folder, so call it now and then. A
    /// save never waits for all of it.
    pub fn tidy_history(&self) -> Result<()> {
        let turn = &self.inner.history.turn;
        let root = self.history_root()?;
        {
            let _turn = turn.lock();
            self.repair_history_index()?;
        }
        let folders = self.history_folders()?;
        let now = SystemTime::now();
        let failed = |error| Error::io(&root, error);
        let mut kept = Vec::new();
        for id in &folders {
            let _turn = turn.lock();
            let folder = root.join(id.as_str());
            let mut versions = read_versions(&folder).map_err(failed)?;
            for version in expired(&versions, now) {
                remove_file(&folder.join(&version.id.0)).map_err(failed)?;
                versions.retain(|kept| kept.id != version.id);
            }
            kept.extend(versions.into_iter().map(|version| (id, version)));
        }
        let mut size: u64 = kept.iter().map(|(_, version)| version.size).sum();
        kept.sort_by_key(|(_, version)| version.saved);
        for (id, version) in kept {
            if size <= MOST_BYTES {
                break;
            }
            remove_file(&root.join(id.as_str()).join(&version.id.0)).map_err(failed)?;
            size -= version.size;
        }
        let mut removed = FxHashSet::default();
        for id in &folders {
            let _turn = turn.lock();
            let folder = root.join(id.as_str());
            if read_versions(&folder).map_err(failed)?.is_empty() {
                remove_file(&folder.join(NOTE_FILE)).map_err(failed)?;
                fs::remove_dir(&folder).ok();
                removed.insert(id);
            }
        }
        if removed.is_empty() {
            return Ok(());
        }
        let _turn = turn.lock();
        self.update_history_index(|notes| {
            notes.retain(|_, id| !removed.contains(id) || root.join(id.as_str()).is_dir());
        })
    }

    /// The folder for the first version of a note.
    fn start_history(
        &self,
        note: &VaultPath,
        index: &index::Notes,
        now: SystemTime,
    ) -> Result<HistoryId> {
        let id = HistoryId::first(note.as_str());
        let is_taken = index.values().any(|taken| *taken == id)
            || self.history_folder(&id)?.join(NOTE_FILE).exists();
        if !is_taken {
            return Ok(id);
        }
        let id = HistoryId::first(&format!("{note}\n{}", milliseconds(now)));
        self.write_note_file(&id, note)?;
        self.update_history_index(|notes| notes.insert(note.as_str().to_owned(), id.clone()))?;
        Ok(id)
    }

    fn forget_typing(&self, path: &VaultPath) {
        let folder = self.inner.key(path);
        let mut typed = self.inner.history.typed.lock();
        typed.retain(|note, _| !note.is_within(&folder));
    }

    /// Moves the versions of one folder into another.
    fn merge_histories(&self, from: &HistoryId, into: &HistoryId) -> Result<()> {
        let (from, into) = (self.history_folder(from)?, self.history_folder(into)?);
        let failed = |error| Error::io(&from, error);
        create_config_folder(&into).map_err(failed)?;
        for version in read_versions(&from).map_err(failed)? {
            let (old, new) = (from.join(&version.id.0), into.join(&version.id.0));
            match rename_exclusive(&old, &new) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => remove_file(&old),
                moved => moved,
            }
            .map_err(failed)?;
        }
        remove_file(&from.join(NOTE_FILE)).map_err(failed)?;
        fs::remove_dir(&from).ok();
        Ok(())
    }

    fn history_folder(&self, id: &HistoryId) -> Result<PathBuf> {
        Ok(self
            .inner
            .locate(&index::history_path().child(id.as_str()))?
            .location)
    }

    fn history_root(&self) -> Result<PathBuf> {
        Ok(self.inner.locate(&index::history_path())?.location)
    }
}

/// The versions in a folder, the oldest first.
fn read_versions(folder: &Path) -> io::Result<Vec<NoteVersion>> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    let mut versions = Vec::new();
    for entry in entries {
        let entry = entry?;
        let metadata = entry.metadata()?;
        let name = entry.file_name();
        if metadata.is_file()
            && let Some(version) = name
                .to_str()
                .and_then(|name| NoteVersion::parse(name, metadata.len()))
        {
            versions.push(version);
        }
    }
    versions.sort_unstable_by_key(|version| version.saved);
    Ok(versions)
}

fn remove_file(location: &Path) -> io::Result<()> {
    match fs::remove_file(location) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn milliseconds(time: SystemTime) -> u128 {
    time.duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
