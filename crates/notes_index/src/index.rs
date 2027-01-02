use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use vault::{Change, Vault, VaultEvent, VaultPath};

use crate::{
    IndexError, Snapshot, cache,
    extract::{read_canvas, read_note},
    snapshot::{ReadNote, Stamp},
    tasks::INBOX,
};

/// How many notes are read before the snapshot has them.
const BATCH: usize = 2048;
const MOST_READERS: usize = 4;
/// With fewer unsaved notes, the next start reads those again in less time than a save takes.
const UNSAVED: usize = 512;

/// The index of a vault under change. One background task owns it and gives snapshots to the
/// others.
pub struct Index {
    vault: Vault,
    snapshot: Snapshot,
    /// Notes to read, because they are new or changed.
    waiting: BTreeSet<VaultPath>,
    unsaved: usize,
}

impl Index {
    /// Starts from the saved index and leaves the notes that changed since then to
    /// [`read_batch`](Self::read_batch). `files` is the vault as it is now.
    pub fn open(vault: Vault, files: &vault::Snapshot) -> Result<Self, IndexError> {
        let mut index = Self {
            snapshot: Snapshot::new()?,
            waiting: BTreeSet::new(),
            unsaved: 0,
            vault,
        };
        for entry in files.entries().filter(|entry| !entry.is_folder()) {
            index.snapshot.add_file(entry.path());
            if is_indexed(entry.path()) {
                index.waiting.insert(entry.path().clone());
            }
        }
        let saved = cache::load(&index.cache_file()).unwrap_or_else(|error| {
            log::info!("reading every note: {error}");
            Vec::new()
        });
        for (path, read) in saved {
            let Some((path, id)) = index.snapshot.paths.get_key_value(&*path) else {
                index.unsaved += 1;
                continue;
            };
            let stamp = files.entry(path).and_then(|entry| entry.stamp());
            if stamp.map(Stamp::from) == Some(read.stamp) && index.waiting.remove(path) {
                index.snapshot.set_note(*id, Some(read));
            }
        }
        index.read_inbox();
        Ok(index)
    }

    fn cache_file(&self) -> PathBuf {
        self.vault.location().join(".pitaya/cache/notes.index")
    }

    /// What the index knows now.
    pub fn snapshot(&mut self) -> Snapshot {
        self.snapshot.note_names.refresh(&self.snapshot.files);
        self.snapshot.waiting = self.waiting.len();
        self.snapshot.clone()
    }

    /// Follows an event of the vault. New and changed notes wait for
    /// [`read_batch`](Self::read_batch).
    pub fn apply(&mut self, event: &VaultEvent) {
        match event {
            VaultEvent::Changed {
                changes, snapshot, ..
            } => {
                for change in changes {
                    self.apply_change(change, snapshot);
                }
            }
            VaultEvent::ConfigChanged(paths) => {
                let inbox = VaultPath::parse(INBOX);
                if inbox.is_ok_and(|inbox| paths.iter().any(|path| inbox.is_within(path))) {
                    self.read_inbox();
                }
            }
            VaultEvent::Replaced { .. } | VaultEvent::Skipped(_) | VaultEvent::RootLost => {}
        }
    }

    /// Follows a vault whose events nobody hears: `files` is the vault as it is now. Notes that
    /// are new or changed wait for [`read_batch`](Self::read_batch).
    pub fn reconcile(&mut self, files: &vault::Snapshot) {
        let is_gone = |path: &VaultPath| files.entry(path).is_none_or(|entry| entry.is_folder());
        let gone = self.snapshot.paths.iter();
        let gone: Vec<_> = gone
            .filter(|(path, _)| is_gone(path))
            .map(|(path, id)| (path.clone(), *id))
            .collect();
        for (path, id) in gone {
            self.snapshot.remove_file(id);
            self.waiting.remove(&path);
            self.unsaved += 1;
        }
        for entry in files.entries().filter(|entry| !entry.is_folder()) {
            let id = self.snapshot.add_file(entry.path());
            let file = self.snapshot.file(id);
            let read = file.and_then(|file| Some(file.note.as_ref()?.stamp));
            if read != entry.stamp().map(Stamp::from) {
                self.wait_for(entry.path());
            }
        }
        self.read_inbox();
    }

    fn apply_change(&mut self, change: &Change, files: &vault::Snapshot) {
        match change {
            Change::Added(entry) | Change::Modified { entry, .. } if !entry.is_folder() => {
                self.snapshot.add_file(entry.path());
                self.wait_for(entry.path());
            }
            Change::Added(_) | Change::Modified { .. } => {}
            Change::Removed(entry) => {
                for (path, id) in self.snapshot.files_within(entry.path()) {
                    self.snapshot.remove_file(id);
                    self.waiting.remove(&path);
                    self.unsaved += 1;
                }
            }
            Change::Renamed { from, to } => {
                self.unsaved += self.snapshot.move_files(from, to);
                let moved = files.entry(to);
                let moved = moved
                    .into_iter()
                    .flat_map(|entry| std::iter::once(entry).chain(entry.descendants()));
                for entry in moved.filter(|entry| !entry.is_folder()) {
                    let id = self.snapshot.add_file(entry.path());
                    if self
                        .snapshot
                        .file(id)
                        .is_some_and(|file| file.note.is_none())
                    {
                        self.wait_for(entry.path());
                    }
                }
            }
        }
    }

    fn wait_for(&mut self, path: &VaultPath) {
        if is_indexed(path) {
            self.waiting.insert(path.clone());
        }
    }

    /// Reads some of the notes that wait, on a few threads. Returns whether more are left.
    pub fn read_batch(&mut self) -> bool {
        let batch: Vec<_> = self.waiting.iter().take(BATCH).cloned().collect();
        let next = AtomicUsize::new(0);
        let vault = &self.vault;
        let read = || {
            let mut notes = Vec::new();
            while let Some(path) = batch.get(next.fetch_add(1, Ordering::Relaxed)) {
                notes.push((path, read(vault, path)));
            }
            notes
        };
        let readers = batch.len().min(MOST_READERS);
        let notes = thread::scope(|scope| {
            let others: Vec<_> = (1..readers).map(|_| scope.spawn(read)).collect();
            let mut notes = read();
            for other in others {
                notes.extend(other.join().unwrap_or_default());
            }
            notes
        });
        self.unsaved += notes.iter().filter(|(_, note)| note.is_some()).count();
        for (path, note) in notes {
            if let Some(id) = self.snapshot.id(path) {
                self.snapshot.set_note(id, note);
            }
        }
        for path in &batch {
            self.waiting.remove(path);
        }
        !self.waiting.is_empty()
    }

    /// Reads the task inbox again. The vault does not report changes that this process makes to
    /// it, so call this after one.
    pub fn read_inbox(&mut self) {
        let Ok(path) = VaultPath::parse(INBOX) else {
            return;
        };
        let note = read(&self.vault, &path);
        self.snapshot.inbox =
            note.and_then(|read| Some(Arc::new((path, Arc::into_inner(read.note)?))));
    }

    /// Writes the index for the next start, when enough of it is new.
    pub fn save(&mut self) -> Result<(), IndexError> {
        if self.unsaved < UNSAVED && self.cache_file().exists() {
            return Ok(());
        }
        cache::save(&self.snapshot, &self.cache_file()).map_err(IndexError::Save)?;
        self.unsaved = 0;
        Ok(())
    }
}

/// Notes, and canvases for their links.
pub(crate) fn is_indexed(path: &VaultPath) -> bool {
    path.is_markdown() || is_canvas(path)
}

pub(crate) fn is_canvas(path: &VaultPath) -> bool {
    let extension = path.split_extension().1;
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("canvas"))
}

fn read(vault: &Vault, path: &VaultPath) -> Option<ReadNote> {
    let note = vault
        .read(path)
        .inspect_err(|error| log::debug!("left out of the notes index: {error}"))
        .ok()?;
    let read = match is_canvas(path) {
        true => read_canvas(&note.text)?,
        false => read_note(&note.text)?,
    };
    Some(ReadNote {
        note: Arc::new(read),
        stamp: Stamp::from(&note.stamp),
    })
}
