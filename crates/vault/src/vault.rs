//! The open vault: validated paths, note storage, file index and change events.
//!
//! Every method that touches the disk blocks. Call them from a background thread and read the
//! file tree from a [`Snapshot`], which needs neither the disk nor a lock.

mod arrivals;
mod cache;
mod error;

language::translations!();
#[cfg(test)]
mod guest_tests;
mod history;
mod import;
mod info;
mod inner;
mod locks;
mod lookup;
mod note;
mod order;
mod outside_file;
mod path;
mod recovered;
#[cfg(test)]
mod recovery_tests;
mod scan;
mod snapshot;
mod staging;
mod state;
mod trash;
mod trashed_comments;
#[cfg(test)]
mod vault_tests;
mod watcher;

use std::{
    borrow::Cow,
    fs::{self, Metadata},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Weak},
    time::SystemTime,
};

use async_channel::Receiver;

pub use arrivals::Arrivals;
pub use cache::{CacheLock, create_config_folder};
pub use error::{Error, Result};
pub use history::{NoteVersion, VersionHash, VersionId, VersionReason};
pub use info::VaultInfo;
pub use note::{Blob, Note, Revision, Saved, decode, encode_like};
pub use order::compare_names;
pub use outside_file::{OutsideFile, OutsideWatcher};
pub use path::{FileName, NameError, PathError, VaultPath, without_paths};
pub use recovered::{RecoveredId, RecoveredItem};
use scan::HiddenNames;
pub use scan::{SkipReason, Skipped};
pub use snapshot::{Descendants, Entry, FileStamp, Snapshot};
pub use state::{StatePath, StatePathError, read_state_of};
pub use trash::{TrashId, TrashedContent, TrashedItem};

use inner::{Inner, Known, Located, Permission, Role};
use locks::PathGuard;
use snapshot::numbered_paths;
use staging::{Replaced, rename_case, rename_exclusive, set_times};
use state::{Territory, config_folder, is_vault_owned};
use watcher::{Subscription, Watcher};

#[derive(Clone)]
pub struct Vault {
    inner: Arc<Inner>,
    /// Whether it writes what [`Vault::set_permission`] refuses.
    is_for_sync: bool,
    /// `None` for a vault that does not follow the changes of other programs.
    _watcher: Option<Arc<Watcher>>,
}

/// A handle that does not keep the vault open.
#[derive(Clone)]
pub struct WeakVault {
    inner: Weak<Inner>,
    is_for_sync: bool,
    watcher: Option<Weak<Watcher>>,
}

impl WeakVault {
    /// Fails with [`Error::Closed`] when nobody has the vault open any more.
    pub fn upgrade(&self) -> Result<Vault> {
        let watcher = match &self.watcher {
            Some(watcher) => Some(watcher.upgrade().ok_or(Error::Closed)?),
            None => None,
        };
        Ok(Vault {
            inner: self.inner.upgrade().ok_or(Error::Closed)?,
            is_for_sync: self.is_for_sync,
            _watcher: watcher,
        })
    }
}

fn entry_on_disk(path: VaultPath, disk_name: &str, metadata: &Metadata) -> Option<Entry> {
    if metadata.is_dir() {
        Some(Entry::folder(path, disk_name))
    } else if metadata.is_file() {
        Some(Entry::file(path, disk_name, FileStamp::new(metadata)))
    } else {
        None
    }
}

/// The times that a file gets when it is written. `None` is the time of the write, or for `created`
/// the one that the file already has. Linux has no way to set when a file was created.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FileTimes {
    pub created: Option<SystemTime>,
    pub modified: Option<SystemTime>,
}

/// Something that happened in the vault. There is one stream, so there must be one receiver, which
/// passes events on to the rest of the app.
#[derive(Debug, Clone)]
pub enum VaultEvent {
    Changed {
        origin: Origin,
        changes: Vec<Change>,
        snapshot: Snapshot,
    },
    /// The text that a note had until this process replaced it. The change itself comes after it.
    Replaced {
        note: VaultPath,
        revision: Revision,
        bytes: Arc<[u8]>,
    },
    /// Another program changed files below `.pitaya/`. A folder stands for everything in it.
    ConfigChanged(Vec<VaultPath>),
    Skipped(Vec<Skipped>),
    /// The vault folder was moved, deleted or unmounted. The last snapshot stays available.
    RootLost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Local,
    External,
}

/// A change to one file or folder. A folder that appears or disappears is followed by a change for
/// everything in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Added(Entry),
    Modified {
        entry: Entry,
        revision: Option<Revision>,
    },
    Removed(Entry),
    /// Everything below a renamed folder moved with it.
    Renamed {
        from: VaultPath,
        to: VaultPath,
    },
}

impl Vault {
    /// Opens the folder at `root`, reads its file tree and starts to follow changes. A vault can be
    /// open only once at a time, across all processes. Others can join it as guests.
    pub fn open(root: impl AsRef<Path>) -> Result<(Self, Receiver<VaultEvent>)> {
        let (vault, receiver) = Self::start(root.as_ref(), Role::Owner)?;
        vault.ensure_info()?;
        Ok((vault, receiver))
    }

    /// Opens a vault that another process may have open, or may open and close meanwhile. Creates
    /// nothing before the first write, so a folder that is not a vault yet is an error.
    pub fn open_guest(root: impl AsRef<Path>) -> Result<(Self, Receiver<VaultEvent>)> {
        Self::start(root.as_ref(), Role::Guest)
    }

    /// Opens a vault as a guest for one look at it, where what other programs change later goes
    /// unnoticed. Following a vault on iOS takes an open file for every note.
    pub fn open_once(root: impl AsRef<Path>) -> Result<Self> {
        let (events, _) = async_channel::unbounded();
        let inner = Arc::new(Inner::prepare(root.as_ref(), Role::Guest, events)?);
        inner.load()?;
        Ok(Self {
            inner,
            is_for_sync: false,
            _watcher: None,
        })
    }

    fn start(root: &Path, role: Role) -> Result<(Self, Receiver<VaultEvent>)> {
        let (events, receiver) = async_channel::unbounded();
        let inner = Arc::new(Inner::prepare(root, role, events)?);
        let subscription = Subscription::new(&inner)?;
        inner.load()?;
        let watcher = subscription.start(inner.clone())?;
        let vault = Self {
            inner,
            is_for_sync: false,
            _watcher: Some(Arc::new(watcher)),
        };
        Ok((vault, receiver))
    }

    /// Opens a vault that does not hear from the operating system, so it notices what other programs
    /// change only when its caller asks, with [`Vault::rescan`].
    ///
    /// Only for phones, where watching takes an open file for every note. The desktop app must use
    /// [`Vault::open`]: there other programs write to the vault while it is open, and without a
    /// watcher the app shows old notes and an old index until a rescan.
    pub fn open_unwatched(root: impl AsRef<Path>) -> Result<(Self, Receiver<VaultEvent>)> {
        let (events, receiver) = async_channel::unbounded();
        let inner = Arc::new(Inner::prepare(root.as_ref(), Role::Owner, events)?);
        inner.load()?;
        let vault = Self {
            inner,
            is_for_sync: false,
            _watcher: None,
        };
        vault.ensure_info()?;
        Ok((vault, receiver))
    }

    pub fn downgrade(&self) -> WeakVault {
        WeakVault {
            inner: Arc::downgrade(&self.inner),
            is_for_sync: self.is_for_sync,
            watcher: self._watcher.as_ref().map(Arc::downgrade),
        }
    }

    /// Refuses changes with [`Error::ReadOnly`] wherever `may_write` says no, until this is called
    /// again. `None` allows everything. What is below `.pitaya/` is never asked about.
    pub fn set_permission(
        &self,
        may_write: Option<impl Fn(&VaultPath) -> bool + Send + Sync + 'static>,
    ) {
        let permission = may_write.map(|may_write| Arc::new(may_write) as Permission);
        *self.inner.permission.write() = permission;
    }

    /// Whether [`Vault::set_permission`] lets a file or folder change.
    pub fn may_write(&self, path: &VaultPath) -> bool {
        let permission = self.inner.permission.read().clone();
        let is_asked = !self.is_for_sync && !path.is_within(&config_folder());
        permission
            .filter(|_| is_asked)
            .is_none_or(|permission| permission(path))
    }

    /// Whether the person may change a state file that everyone in the vault shares. The vault itself
    /// writes it all the same.
    pub fn may_share(&self, path: &StatePath) -> bool {
        let permission = self.inner.permission.read().clone();
        permission.is_none_or(|permission| permission(path.as_vault_path()))
    }

    /// The same vault for sync, which also writes what this person may only read.
    pub fn for_sync(&self) -> Self {
        Self {
            is_for_sync: true,
            ..self.clone()
        }
    }

    pub fn location(&self) -> &Path {
        &self.inner.root
    }

    /// Where a file of the vault is, with the separators of the system, to show or to hand to it.
    pub fn location_of(&self, path: &VaultPath) -> PathBuf {
        let location = self.inner.root.join(path.as_str());
        location.components().collect()
    }

    /// Whether the folder that was opened is still where it was.
    pub fn is_present(&self) -> bool {
        self.inner.is_root_present()
    }

    pub fn snapshot(&self) -> Snapshot {
        self.inner.snapshot()
    }

    /// Which of these folders the vault does not have, after a new look at all of it. It fails when any
    /// part could not be read, because then a folder that was not found may still be there.
    pub fn missing_folders(&self, folders: &[VaultPath]) -> Result<Vec<VaultPath>> {
        self.inner.missing_folders(folders)
    }

    pub fn rescan(&self) -> Result<()> {
        self.inner.rescan()
    }

    /// Takes files and folders whose name starts with a dot into the index, or leaves them out, as
    /// a vault does at first. `.git` and `.pitaya` are never in it. Reads the whole tree when this
    /// changes anything.
    pub fn show_hidden_files(&self, are_shown: bool) -> Result<()> {
        self.inner.set_hidden(if are_shown {
            HiddenNames::Shown
        } else {
            HiddenNames::LeftOut
        })
    }

    /// Brings one folder of the index in line with the disk, without waiting for the operating
    /// system to report what other programs did there.
    pub fn refresh(&self, folder: &VaultPath) -> Result<()> {
        self.inner.refresh(folder)
    }

    pub fn read(&self, path: &VaultPath) -> Result<Note> {
        let blob = self.read_bytes(path)?;
        match decode(blob.bytes) {
            Ok(text) => Ok(Note {
                path: blob.path,
                text,
                revision: blob.revision,
                stamp: blob.stamp,
            }),
            Err(_) => Err(Error::NotUtf8(blob.path)),
        }
    }

    pub fn read_bytes(&self, path: &VaultPath) -> Result<Blob> {
        let Located { path, location } = self.inner.locate(path)?;
        let read = || {
            let mut file = lookup::open(&location)?;
            let stamp = FileStamp::new(&file.metadata()?);
            let mut bytes = Vec::with_capacity(usize::try_from(stamp.size).unwrap_or_default());
            io::Read::read_to_end(&mut file, &mut bytes)?;
            Ok((bytes, stamp))
        };
        let (bytes, stamp) = read().map_err(|error| {
            // The folder can go away after it was found.
            let lost = self.inner.check_root().err();
            lost.unwrap_or_else(|| Error::at(&path, &location, error))
        })?;
        Ok(Blob {
            revision: Revision::of(&bytes),
            path,
            bytes,
            stamp,
        })
    }

    /// Where a file or folder is on the disk, for code that must open it itself. An error when a
    /// symbolic link is on the way, because that can lead out of the vault.
    pub fn locate(&self, path: &VaultPath) -> Result<PathBuf> {
        Ok(self.inner.locate(path)?.location)
    }

    /// One file or folder, whether the index has it or not. A folder comes without its content.
    pub fn stat(&self, path: &VaultPath) -> Result<Entry> {
        let Located { path, location } = self.inner.locate(path)?;
        let metadata = lookup::metadata(&location);
        let metadata = metadata.map_err(|error| Error::at(&path, &location, error))?;
        let name = path.name().to_owned();
        entry_on_disk(path.clone(), &name, &metadata).ok_or(Error::NotFound(path))
    }

    /// What is directly in a folder, whether the index has it or not, by name. Symbolic links and
    /// names that have no path in the vault are left out.
    pub fn list(&self, folder: &VaultPath) -> Result<Vec<Entry>> {
        let Located { path, location } = self.inner.locate(folder)?;
        let failed = |error| Error::at(&path, &location, error);
        let mut entries = Vec::new();
        for file in fs::read_dir(&location).map_err(failed)? {
            let file = file.map_err(failed)?;
            let Some(name) = file.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            let Some(path) = path.descendant_on_disk(&name) else {
                continue;
            };
            match file.metadata() {
                Ok(metadata) => entries.extend(entry_on_disk(path, &name, &metadata)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(failed(error)),
            }
        }
        entries.sort_unstable_by(|left, right| left.path().cmp(right.path()));
        Ok(entries)
    }

    pub fn create(&self, path: &VaultPath, content: impl AsRef<[u8]>) -> Result<Saved> {
        self.create_with(path, content, FileTimes::default())
    }

    pub fn create_with(
        &self,
        path: &VaultPath,
        content: impl AsRef<[u8]>,
        times: FileTimes,
    ) -> Result<Saved> {
        let (claim, outermost) = self.claim_new(path, None)?;
        let located = self.inner.locate(path)?;
        self.create_parent(path)?;
        let staged = self
            .inner
            .staging
            .new_file(content.as_ref())
            .and_then(|staged| staged.set_times(times).map(|()| staged))
            .map_err(|error| Error::io(&located.location, error))?;
        let revision = staged.revision();
        staged
            .place(&located.location)
            .map_err(|error| Error::at(&located.path, &located.location, error))?;
        self.inner.remember(path, Known::File(revision));
        self.settle(claim, &[outermost]);
        Ok(Saved {
            path: located.path,
            revision,
        })
    }

    pub fn create_folder(&self, path: &VaultPath) -> Result<()> {
        let (claim, outermost) = self.claim_new(path, None)?;
        let located = self.inner.locate(path)?;
        if lookup::metadata(&located.location).is_ok() {
            return Err(Error::AlreadyExists(located.path));
        }
        self.inner.create_folders(path)?;
        self.settle(claim, &[outermost]);
        Ok(())
    }

    /// Saves new text for a note that was read at `base`. Fails with [`Error::Conflict`], without
    /// writing, when the note has changed since. A note keeps its byte order
    /// mark and its CRLF line endings. Its history keeps the text that it had.
    pub fn edit(&self, path: &VaultPath, base: Revision, text: &str) -> Result<Saved> {
        let times = FileTimes::default();
        self.rewrite(path, base, VersionReason::External, times, |current| {
            encode_like(current, text)
        })
    }

    /// Does the same for text that a person is typing, which is saved often. The history keeps only
    /// some of these texts.
    pub fn save_typing(&self, path: &VaultPath, base: Revision, text: &str) -> Result<Saved> {
        let times = FileTimes::default();
        self.rewrite(path, base, VersionReason::Edit, times, |current| {
            encode_like(current, text)
        })
    }

    pub fn replace(&self, path: &VaultPath, base: Revision, bytes: &[u8]) -> Result<Saved> {
        self.replace_with(path, base, bytes, FileTimes::default())
    }

    /// Sets the times even when the file has these bytes already.
    pub fn replace_with(
        &self,
        path: &VaultPath,
        base: Revision,
        bytes: &[u8],
        times: FileTimes,
    ) -> Result<Saved> {
        self.rewrite(path, base, VersionReason::External, times, |_| {
            Cow::Borrowed(bytes)
        })
    }

    fn rewrite<'a>(
        &self,
        path: &VaultPath,
        base: Revision,
        reason: VersionReason,
        times: FileTimes,
        content: impl FnOnce(&[u8]) -> Cow<'a, [u8]>,
    ) -> Result<Saved> {
        self.check_writable(path)?;
        let claim = self.inner.locks.acquire([self.inner.key(path)]);
        let Located { path, location } = self.inner.locate(path)?;
        let failed = |error| Error::at(&path, &location, error);
        let conflict = |current| Error::Conflict {
            path: path.clone(),
            expected: base,
            current,
        };

        let current = lookup::read(&location).map_err(failed)?;
        let current_revision = Revision::of(&current);
        if current_revision != base {
            return Err(conflict(current_revision));
        }
        let content = content(&current);
        if *content == *current {
            if times != FileTimes::default() {
                set_times(&location, times).map_err(failed)?;
                self.inner.remember(&path, Known::File(base));
                self.settle(claim, std::slice::from_ref(&path));
            }
            return Ok(Saved {
                path,
                revision: base,
            });
        }
        self.keep_replaced(&path, &current, base, reason);
        let staged = self
            .inner
            .staging
            .new_version(&location, &content)
            .and_then(|staged| staged.set_times(times).map(|()| staged))
            .map_err(failed)?;
        let revision = staged.revision();
        if let Replaced::Superseded(current) = staged.replace(&location, base).map_err(failed)? {
            return Err(conflict(current));
        }
        self.inner.remember(&path, Known::File(revision));
        if path.is_markdown() && !path.is_config() {
            self.inner.send(VaultEvent::Replaced {
                note: path.clone(),
                revision: base,
                bytes: current.into(),
            });
        }
        self.settle(claim, std::slice::from_ref(&path));
        Ok(Saved { path, revision })
    }

    /// Renames or moves a file or folder. Creates missing folders on the way to `to` and never
    /// replaces what is there. Returns the new path as stored.
    pub fn rename(&self, from: &VaultPath, to: &VaultPath) -> Result<VaultPath> {
        let inner = &self.inner;
        self.check_writable(from)?;
        let (from_key, to_key) = (inner.key(from), inner.key(to));
        if from_key != to_key && to_key.is_within(&from_key) {
            return Err(Error::IntoItself {
                from: from.clone(),
                to: to.clone(),
            });
        }
        let depth = from.components().count();
        self.check_arrivals(self.files_at(from).into_iter().map(|file| {
            let below = file.components().skip(depth);
            below.fold(to.clone(), |path, name| path.child(name))
        }))?;
        let (claim, outermost) = self.claim_new(to, Some(from))?;
        let source = inner.locate(from)?;
        lookup::metadata(&source.location)
            .map_err(|error| Error::at(&source.path, &source.location, error))?;
        let folder = inner.locate(&to.parent().unwrap_or_else(VaultPath::root))?;
        let target = Located {
            path: folder.path.child(to.name()),
            location: folder.location.join(to.name()),
        };
        if source.path == target.path {
            return Ok(target.path);
        }

        let notes = self.files_at(&source.path);
        self.create_parent(to)?;
        if outermost != *to {
            inner.observe(&[outermost], Origin::Local);
        }
        if from_key == to_key {
            rename_case(&source.location, &target.location)
        } else {
            rename_exclusive(&source.location, &target.location)
        }
        .map_err(|error| Error::at(&target.path, &target.location, error))?;

        self.move_history(&source.path, &target.path, &notes);
        let known = inner.recall(from);
        inner.forget(from);
        if inner.territory(from) == Territory::Config {
            inner.remember(from, Known::Absent);
        }
        if inner.territory(to) == Territory::Config && target.location.is_dir() {
            inner.remember(to, Known::Folder);
        } else if let Some(known) = known {
            inner.remember(to, known);
        }
        if [from, to].map(|path| inner.territory(path)) == [Territory::Indexed; 2]
            && inner.snapshot().contains(&source.path)
        {
            inner.commit(Origin::Local, |snapshot| {
                if snapshot.relocate(&source.path, &target.path) {
                    vec![Change::Renamed {
                        from: source.path.clone(),
                        to: target.path.clone(),
                    }]
                } else {
                    Vec::new()
                }
            });
        }
        self.settle(claim, &[source.path, target.path.clone()]);
        Ok(target.path)
    }

    /// Writes a copy of a file next to it. `edit` makes its content.
    pub fn duplicate(
        &self,
        path: &VaultPath,
        edit: impl FnOnce(Vec<u8>) -> Vec<u8>,
    ) -> Result<Saved> {
        let original = self.read_bytes(path)?;
        let (stem, extension) = original.path.split_extension();
        let extension = extension.map_or_else(String::new, |extension| format!(".{extension}"));
        let folder = original.path.parent().unwrap_or_else(VaultPath::root);
        let copy = folder.child(&format!("{stem} (copy){extension}"));
        let content = edit(original.bytes);
        first_free(&copy, |candidate| self.create(candidate, &content))
    }

    /// Moves a file or folder to the trash of the vault, from which it can be restored.
    ///
    /// The trash is `.pitaya/trash` and not the one of the operating system. A rename inside the
    /// vault is atomic, works on network drives and servers, needs no permission prompt, and keeps
    /// enough information to restore the note where it was.
    pub fn delete(&self, path: &VaultPath) -> Result<TrashId> {
        self.check_writable(path)?;
        let claim = self.inner.locks.acquire([self.inner.key(path)]);
        let Located { path, location } = self.inner.locate(path)?;
        let failed = |error| Error::at(&path, &location, error);
        lookup::metadata(&location).map_err(failed)?;
        let files = self.files_at(&path);
        let id = self
            .inner
            .trash
            .put(&self.inner.staging, &location, &path)
            .map_err(failed)?;
        self.move_history(&path, &trashed_path(&id, &path), &files);
        self.inner.forget(&path);
        if self.inner.territory(&path) == Territory::Config {
            self.inner.remember(&path, Known::Absent);
        }
        self.settle(claim, std::slice::from_ref(&path));
        self.trash_comments(&id, &path);
        Ok(id)
    }

    /// Moves a file to the trash if it still holds `base`. Fails with [`Error::Conflict`], and
    /// leaves the file in place, when it has changed since.
    pub fn delete_version(&self, path: &VaultPath, base: Revision) -> Result<TrashId> {
        let conflict = |current| Error::Conflict {
            path: path.clone(),
            expected: base,
            current,
        };
        let current = self.read_bytes(path)?.revision;
        if current != base {
            return Err(conflict(current));
        }
        let id = self.delete(path)?;
        let trash = &self.inner.trash;
        let stored = trash.get(&id).map_err(|error| self.trash_error(error))?;
        let deleted = trash.item(&id, &stored.path);
        let current = lookup::read(&deleted).map_err(|error| Error::io(&deleted, error))?;
        let current = Revision::of(&current);
        if current != base {
            self.restore(&id)?;
            return Err(conflict(current));
        }
        Ok(id)
    }

    pub fn trash(&self) -> Result<Vec<TrashedItem>> {
        self.inner
            .trash
            .items()
            .map_err(|error| self.trash_error(error))
    }

    pub fn read_trashed(&self, id: &TrashId) -> Result<TrashedContent> {
        let read = self.inner.trash.read(id);
        read.map_err(|error| self.trash_error(error))
    }

    /// Deletes what is in the trash, and every earlier version of it. It cannot come back.
    pub fn delete_trashed(&self, id: &TrashId) -> Result<()> {
        let trash = &self.inner.trash;
        let item = trash.get(id).map_err(|error| self.trash_error(error))?;
        self.forget_history(&trashed_path(id, &item.path), &[])?;
        // Another app, or an earlier version of this one, left the versions where the note was.
        let place = self.inner.locate(&item.path);
        if place.is_ok_and(|place| lookup::metadata(&place.location).is_err()) {
            let content = trash.read_folder(&item);
            let files = content.map_err(|error| self.trash_error(error))?;
            let files = files
                .iter()
                .filter_map(|file| item.path.descendant_on_disk(file));
            let files: Vec<_> = files.chain([item.path.clone()]).collect();
            self.forget_history(&item.path, &files)?;
        }
        let removed = trash.remove_comments(id).and_then(|()| trash.remove(id));
        removed.map_err(|error| self.trash_error(error))
    }

    pub fn restore(&self, id: &TrashId) -> Result<VaultPath> {
        let trash = &self.inner.trash;
        let item = trash.get(id).map_err(|error| self.trash_error(error))?;
        let files = trash.read_folder(&item);
        let files = files.map_err(|error| self.trash_error(error))?;
        let restored = first_free(&item.path, |candidate| {
            self.check_arrivals_below(candidate, &files)?;
            let (claim, outermost) = self.claim_new(candidate, None)?;
            let located = self.inner.locate(candidate)?;
            self.create_parent(candidate)?;
            rename_exclusive(&trash.item(id, &item.path), &located.location)
                .map_err(|error| Error::at(&located.path, &located.location, error))?;
            self.settle(claim, &[outermost]);
            Ok(located.path)
        })?;
        self.move_history(&trashed_path(id, &item.path), &restored, &[]);
        if let Err(error) = self.restore_comments(id, &item.path, &restored) {
            log::warn!("the comments of {restored} are still in the trash: {error}");
        }
        trash.remove(id).map_err(|error| self.trash_error(error))?;
        Ok(restored)
    }

    /// Removes the folder that a file was in when nothing is left in it, and then the folders around
    /// it that this leaves empty. Hidden files count, so a folder with one of them stays.
    pub fn remove_emptied_folders(&self, file: &VaultPath) -> Result<()> {
        let mut parent = file.parent();
        while let Some(folder) = parent.filter(|folder| !folder.is_root()) {
            if self.inner.territory(&folder) != Territory::Indexed || !self.remove_empty(&folder)? {
                break;
            }
            parent = folder.parent();
        }
        Ok(())
    }

    /// Returns whether the folder is gone. The system refuses to remove a folder with something in
    /// it, so nothing that another program adds meanwhile can be lost.
    fn remove_empty(&self, folder: &VaultPath) -> Result<bool> {
        let claim = self.inner.locks.acquire([self.inner.key(folder)]);
        let Located { path, location } = self.inner.locate(folder)?;
        match lookup::when_free(|| fs::remove_dir(&location)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => return Ok(false),
            Err(error) => return Err(Error::at(&path, &location, error)),
        }
        self.inner.forget(&path);
        self.settle(claim, &[path]);
        Ok(true)
    }

    /// The file at `path`, or every file below it.
    fn files_at(&self, path: &VaultPath) -> Vec<VaultPath> {
        let snapshot = self.snapshot();
        let Some(entry) = snapshot.entry(path) else {
            return vec![path.clone()];
        };
        let all = std::iter::once(entry).chain(entry.descendants());
        let files = all.filter(|entry| !entry.is_folder());
        files.map(|entry| entry.path().clone()).collect()
    }

    /// A folder may change when everything in it may.
    fn check_writable(&self, path: &VaultPath) -> Result<()> {
        if path.is_root() || is_vault_owned(path) {
            return Err(Error::Reserved(path.clone()));
        }
        let mut files = self.files_at(path);
        if files.is_empty() {
            files.push(path.clone());
        }
        self.check_arrivals(files.into_iter())
    }

    /// Asks about each file of a folder that comes to a new place, because the files there can have
    /// rules of their own.
    fn check_arrivals(&self, mut files: impl Iterator<Item = VaultPath>) -> Result<()> {
        match files.find(|file| !self.may_write(file)) {
            Some(file) => Err(Error::ReadOnly(file)),
            None => Ok(()),
        }
    }

    pub(crate) fn check_arrivals_below(&self, folder: &VaultPath, files: &[String]) -> Result<()> {
        let files = files
            .iter()
            .filter_map(|file| folder.descendant_on_disk(file));
        self.check_arrivals(files)
    }

    fn trash_error(&self, error: io::Error) -> Error {
        Error::io(self.inner.trash.folder(), error)
    }

    /// Claims a path that is about to appear, together with the outermost folder that has to be
    /// created for it.
    fn claim_new(
        &self,
        path: &VaultPath,
        also: Option<&VaultPath>,
    ) -> Result<(PathGuard<'_>, VaultPath)> {
        self.check_writable(path)?;
        let outermost = match self.inner.territory(path) {
            Territory::Indexed => self.snapshot().outermost_unindexed(path),
            Territory::Config | Territory::Ignored => path.clone(),
        };
        let paths = [Some(path), Some(&outermost), also];
        let claim = self
            .inner
            .locks
            .acquire(paths.into_iter().flatten().map(|path| self.inner.key(path)));
        Ok((claim, outermost))
    }

    fn create_parent(&self, path: &VaultPath) -> Result<()> {
        match path.parent() {
            Some(folder) => self.inner.create_folders(&folder),
            None => Ok(()),
        }
    }

    /// Brings the index in line with a finished operation while its paths are still claimed.
    fn settle(&self, claim: PathGuard<'_>, paths: &[VaultPath]) {
        let deferred = self.inner.observe(paths, Origin::Local);
        drop(claim);
        self.inner.reconcile(deferred, Origin::Local);
    }
}

/// Where something is while it is in the trash.
fn trashed_path(id: &TrashId, path: &VaultPath) -> VaultPath {
    let folder = config_folder().child("trash").child(id.as_str());
    folder.child(path.name())
}

fn first_free<T>(path: &VaultPath, place: impl Fn(&VaultPath) -> Result<T>) -> Result<T> {
    for candidate in numbered_paths(path) {
        match place(&candidate) {
            Err(Error::AlreadyExists(_)) => {}
            placed => return placed,
        }
    }
    Err(Error::AlreadyExists(path.clone()))
}
