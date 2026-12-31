use std::{
    ffi::OsStr,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

use async_channel::Sender;
use parking_lot::{Mutex, RwLock};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    Change, Error, Origin, Result, VaultEvent,
    cache::{self, FileLock},
    history::History,
    locks::PathLocks,
    lookup,
    note::Revision,
    path::{CaseRule, PathKey, VaultPath, nfc},
    recovered::Recovered,
    scan::{HiddenNames, Scan, SkipReason, Skipped},
    snapshot::{Entry, FileId, FileStamp, Snapshot},
    staging::Staging,
    state::{GUESTS_FOLDER, LOCK_FILE, STAGING_FOLDER, Territory, config_folder, territory},
    trash::Trash,
};

/// Paths observed under one claim, so that a large batch does not hold up saves for long.
const OBSERVED_AT_ONCE: usize = 256;

/// Says whether a file or folder may change.
pub(crate) type Permission = Arc<dyn Fn(&VaultPath) -> bool + Send + Sync>;

pub(crate) struct Inner {
    pub root: PathBuf,
    root_id: FileId,
    pub case: CaseRule,
    pub locks: PathLocks,
    pub staging: Staging,
    pub trash: Trash,
    pub recovered: Recovered,
    pub history: History,
    snapshot: RwLock<Snapshot>,
    hidden: RwLock<HiddenNames>,
    pub permission: RwLock<Option<Permission>>,
    index_writer: Mutex<()>,
    known: Mutex<FxHashMap<PathKey, Known>>,
    events: Sender<VaultEvent>,
    _lock: Option<FileLock>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The one process that holds the vault lock.
    Owner,
    /// A process that works beside the owner, or without one.
    Guest,
}

/// What this process last wrote or saw at a path it has written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Known {
    File(Revision),
    Folder,
    Absent,
}

pub(crate) struct Located {
    pub path: VaultPath,
    pub location: PathBuf,
}

enum Update {
    Insert(Entry),
    Modify(Entry, Option<Revision>),
    Touch(Entry),
    Rename(VaultPath, VaultPath),
    Remove(VaultPath),
}

impl Inner {
    /// An owner claims the vault and removes what a crash left behind. The index stays empty until
    /// `load`, so a watcher can start in between and miss nothing.
    pub fn prepare(root: &Path, role: Role, events: Sender<VaultEvent>) -> Result<Self> {
        let root = dunce::canonicalize(root).map_err(|error| Error::io(root, error))?;
        let metadata = fs::metadata(&root).map_err(|error| Error::io(&root, error))?;
        if !metadata.is_dir() {
            return Err(Error::NotAFolder(root));
        }
        let root_id = FileId::at(&root).map_err(|error| Error::io(&root, error))?;

        let config = root.join(config_folder().as_str());
        let cache = config.join("cache");
        let guests = cache.join(GUESTS_FOLDER);
        let recovered = Recovered::new(config.join("recovered"));
        let (lock, staging) = match role {
            Role::Owner => {
                for folder in [&config, &cache] {
                    create_real_folder(folder).map_err(|error| Error::io(folder, error))?;
                }
                let lock = claim(&cache.join(LOCK_FILE), &root)?;
                Staging::clear_guests(&guests, &recovered)
                    .map_err(|error| Error::io(&guests, error))?;
                let staging = cache.join(STAGING_FOLDER);
                let staging = Staging::open(staging.clone(), &recovered)
                    .map_err(|error| Error::io(&staging, error))?;
                (Some(lock), staging)
            }
            Role::Guest => {
                if !is_real_folder(&config).map_err(|error| Error::io(&config, error))? {
                    return Err(Error::NotAFolder(config));
                }
                (None, Staging::for_guest(guests))
            }
        };
        let case = detect_case_rule(&config).map_err(|error| Error::io(&config, error))?;

        Ok(Self {
            root_id,
            case,
            locks: PathLocks::default(),
            staging,
            trash: Trash::new(config.join("trash")),
            recovered,
            history: History::default(),
            snapshot: RwLock::new(Snapshot::new(Vec::new(), case)),
            hidden: RwLock::default(),
            permission: RwLock::default(),
            index_writer: Mutex::new(()),
            known: Mutex::default(),
            events,
            root,
            _lock: lock,
        })
    }

    pub fn load(&self) -> Result<()> {
        let mut scan = Scan::read(&self.root, &VaultPath::root(), self.hidden())
            .map_err(|error| Error::io(&self.root, error))?;
        self.report_skipped(std::mem::take(&mut scan.skipped));
        *self.snapshot.write() = Snapshot::new(scan.into_children(), self.case);
        Ok(())
    }

    pub fn missing_folders(&self, folders: &[VaultPath]) -> Result<Vec<VaultPath>> {
        self.check_root()?;
        let scan = Scan::read(&self.root, &VaultPath::root(), HiddenNames::Shown)
            .map_err(|error| Error::io(&self.root, error))?;
        self.check_root()?;
        if !scan.is_complete {
            return Err(Error::Incomplete(self.root.clone()));
        }
        let found = Snapshot::new(scan.into_children(), self.case);
        let is_missing = |folder: &&VaultPath| !found.entry(folder).is_some_and(Entry::is_folder);
        Ok(folders.iter().filter(is_missing).cloned().collect())
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.read().clone()
    }

    fn hidden(&self) -> HiddenNames {
        *self.hidden.read()
    }

    pub fn territory(&self, path: &VaultPath) -> Territory {
        territory(path, self.hidden())
    }

    pub fn set_hidden(&self, hidden: HiddenNames) -> Result<()> {
        if std::mem::replace(&mut *self.hidden.write(), hidden) == hidden {
            return Ok(());
        }
        self.refresh(&VaultPath::root())
    }

    pub fn key(&self, path: &VaultPath) -> PathKey {
        self.case.key(path)
    }

    pub fn locate(&self, path: &VaultPath) -> Result<Located> {
        self.check_root()?;
        let resolved = self.snapshot().resolve(path);
        let mut location = self.root.clone();
        for component in resolved.location.components() {
            location.push(component);
            match lookup::metadata(&location) {
                Ok(metadata) if metadata.is_symlink() => {
                    return Err(Error::Symlink(resolved.path));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => break,
                Err(error) => return Err(Error::io(&location, error)),
            }
        }
        Ok(Located {
            location: self.root.join(&resolved.location),
            path: resolved.path,
        })
    }

    pub fn create_folders(&self, folder: &VaultPath) -> Result<()> {
        let located = self.locate(folder)?;
        if located.location.is_dir() {
            return Ok(());
        }
        let mut missing = VaultPath::root();
        let mut location = self.root.clone();
        let below_root = located
            .location
            .strip_prefix(&self.root)
            .unwrap_or(&located.location);
        for (name, disk_name) in located.path.components().zip(below_root.components()) {
            missing = missing.child(name);
            location.push(disk_name);
            match fs::create_dir(&location) {
                Ok(()) => self.remember(&missing, Known::Folder),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(Error::at(&missing, &location, error)),
            }
        }
        Ok(())
    }

    pub fn remember(&self, path: &VaultPath, known: Known) {
        self.known.lock().insert(self.key(path), known);
    }

    pub fn recall(&self, path: &VaultPath) -> Option<Known> {
        self.known.lock().get(&self.key(path)).copied()
    }

    pub fn forget(&self, path: &VaultPath) {
        let folder = self.key(path);
        self.known.lock().retain(|key, _| !key.is_within(&folder));
    }

    /// Whether this process created the folder and has not been told so yet. A later report means
    /// that another program replaced it.
    fn forget_own_folder(&self, path: &VaultPath) -> bool {
        let mut known = self.known.lock();
        let key = self.key(path);
        let is_own = known.get(&key) == Some(&Known::Folder);
        if is_own {
            known.remove(&key);
        }
        is_own
    }

    pub fn send(&self, event: VaultEvent) {
        if self.events.try_send(event).is_err() {
            log::debug!("a vault event had no receiver");
        }
    }

    fn report_skipped(&self, skipped: Vec<Skipped>) {
        if !skipped.is_empty() {
            self.send(VaultEvent::Skipped(skipped));
        }
    }

    /// Publishes a new snapshot. Events leave in the order of the snapshots they describe.
    pub fn commit(&self, origin: Origin, update: impl FnOnce(&mut Snapshot) -> Vec<Change>) {
        let writer = self.index_writer.lock();
        let mut next = self.snapshot();
        let changes = update(&mut next);
        next.advance();
        let previous = std::mem::replace(&mut *self.snapshot.write(), next.clone());
        if !changes.is_empty() {
            self.send(VaultEvent::Changed {
                origin,
                changes,
                snapshot: next,
            });
        }
        drop(writer);
        drop(previous);
    }

    pub fn reconcile(&self, paths: Vec<VaultPath>, origin: Origin) {
        let mut seen = FxHashSet::default();
        let mut pending = paths;
        while !pending.is_empty() {
            pending.retain(|path| seen.insert(path.clone()));
            pending.sort_unstable();
            let mut next = Vec::new();
            for batch in pending.chunks(OBSERVED_AT_ONCE) {
                let guard = self.locks.acquire(batch.iter().map(|path| self.key(path)));
                next.extend(self.observe(batch, origin));
                drop(guard);
            }
            pending = next;
        }
    }

    /// Compares `paths` with the disk and commits the differences. The caller has claimed them.
    /// Returns paths that need the same treatment under their own claim.
    pub fn observe(&self, paths: &[VaultPath], origin: Origin) -> Vec<VaultPath> {
        let snapshot = self.snapshot();
        let mut observation = Observation {
            inner: self,
            origin,
            updates: Vec::new(),
            skipped: Vec::new(),
            config: Vec::new(),
            deferred: Vec::new(),
        };
        for path in paths {
            match self.territory(path) {
                _ if path.is_root() => observation.list_folder(snapshot.root(), &self.root),
                Territory::Indexed => observation.indexed(&snapshot, path),
                Territory::Config => observation.config(path),
                // It was in the index while the vault showed hidden files.
                Territory::Ignored => {
                    if let Some(entry) = snapshot.entry(path) {
                        observation.remove(entry);
                    }
                }
            }
        }
        let Observation {
            updates,
            skipped,
            config,
            deferred,
            ..
        } = observation;

        let removes = updates
            .iter()
            .any(|update| matches!(update, Update::Remove(_)));
        if removes && !self.is_root_present() {
            return Vec::new();
        }
        self.report_skipped(skipped);
        if !updates.is_empty() {
            self.commit(origin, |snapshot| {
                updates
                    .into_iter()
                    .flat_map(|update| apply(snapshot, update))
                    .collect()
            });
        }
        if !config.is_empty() {
            self.send(VaultEvent::ConfigChanged(config));
        }
        deferred
    }

    /// Whether the folder that was opened is still there. An unmounted or moved vault looks empty,
    /// and that must not read as every note being deleted.
    pub fn is_root_present(&self) -> bool {
        fs::metadata(&self.root).is_ok_and(|metadata| metadata.is_dir())
            && FileId::at(&self.root).is_ok_and(|id| id == self.root_id)
    }

    pub fn check_root(&self) -> Result<()> {
        if self.is_root_present() {
            Ok(())
        } else {
            Err(Error::RootLost(self.root.clone()))
        }
    }

    pub fn rescan(&self) -> Result<()> {
        if let Err(error) = self.check_root() {
            self.send(VaultEvent::RootLost);
            return Err(error);
        }
        self.refresh(&VaultPath::root())?;
        self.send(VaultEvent::ConfigChanged(vec![config_folder()]));
        Ok(())
    }

    pub fn refresh(&self, folder: &VaultPath) -> Result<()> {
        let Located { path, location } = self.locate(folder)?;
        let snapshot = self.snapshot();
        let indexed = snapshot.entry(&path).filter(|entry| entry.is_folder());
        let Some(indexed) = indexed.filter(|_| location.is_dir()) else {
            self.reconcile(vec![path], Origin::External);
            return Ok(());
        };
        let scan = Scan::read(&location, &path, self.hidden())
            .map_err(|error| Error::io(&location, error))?;
        let (paths, skipped) = scan.compare(indexed);
        self.report_skipped(skipped);
        self.reconcile(paths, Origin::External);
        Ok(())
    }
}

struct Observation<'a> {
    inner: &'a Inner,
    origin: Origin,
    updates: Vec<Update>,
    skipped: Vec<Skipped>,
    config: Vec<VaultPath>,
    deferred: Vec<VaultPath>,
}

enum Found {
    Nothing,
    File(FileStamp),
    Folder,
    Unsupported(SkipReason),
}

impl Observation<'_> {
    fn indexed(&mut self, snapshot: &Snapshot, path: &VaultPath) {
        let outermost = snapshot.outermost_unindexed(path);
        if outermost != *path {
            self.deferred.push(outermost);
            return;
        }
        let resolved = snapshot.resolve(path);
        let location = self.inner.root.join(resolved.location);
        let entry = snapshot.entry(path);
        let found = look_at(&location);

        if let Found::Unsupported(reason) = found {
            self.skipped.push(Skipped { location, reason });
            if let Some(entry) = entry
                && reason != SkipReason::Unreadable
            {
                self.remove(entry);
            }
            return;
        }
        let Some(entry) = entry else {
            let (location, found) = match found {
                Found::Nothing => find_decomposed(location, path.name()),
                found => (location, found),
            };
            return self.insert(path, &location, &found);
        };
        match found {
            Found::File(stamp) if !entry.is_folder() => {
                let entry = self.follow_case(entry, path, &location);
                self.compare_file(&entry, &location, stamp);
            }
            Found::Folder if entry.is_folder() => {
                let entry = self.follow_case(entry, path, &location);
                self.list_folder(&entry, &location);
            }
            Found::Nothing => self.remove(entry),
            found => {
                self.remove(entry);
                self.insert(path, &location, &found);
            }
        }
    }

    fn insert(&mut self, path: &VaultPath, location: &Path, found: &Found) {
        if self.origin == Origin::External {
            self.inner.forget(path);
        }
        let name = location
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or(path.name());
        match found {
            Found::File(stamp) => {
                let entry = Entry::file(path.clone(), name, *stamp);
                self.updates.push(Update::Insert(entry));
            }
            Found::Folder => match Scan::read(location, path, self.inner.hidden()) {
                Ok(mut scan) => {
                    self.skipped.append(&mut scan.skipped);
                    let children = scan.into_children();
                    let entry = Entry::folder(path.clone(), name).with_children(children);
                    self.updates.push(Update::Insert(entry));
                }
                Err(error) => log::warn!("could not read {}: {error}", location.display()),
            },
            Found::Nothing | Found::Unsupported(_) => {}
        }
    }

    fn remove(&mut self, entry: &Entry) {
        self.inner.forget(entry.path());
        self.updates.push(Update::Remove(entry.path().clone()));
    }

    fn follow_case(&mut self, entry: &Entry, path: &VaultPath, location: &Path) -> Entry {
        if entry.name() == path.name() {
            return entry.clone();
        }
        let Some(name) = dunce::canonicalize(location)
            .ok()
            .and_then(|actual| Some(nfc(actual.file_name()?.to_str()?).into_owned()))
        else {
            return entry.clone();
        };
        if name == entry.name() || !self.inner.case.same_name(&name, entry.name()) {
            return entry.clone();
        }
        let folder = entry.path().parent().unwrap_or_else(VaultPath::root);
        let to = folder.child(&name);
        self.updates
            .push(Update::Rename(entry.path().clone(), to.clone()));
        entry.moved_to(to)
    }

    /// After an own write only the content decides, because a second write within the clock
    /// resolution of the file system can leave size and time unchanged.
    fn compare_file(&mut self, entry: &Entry, location: &Path, stamp: FileStamp) {
        let current = Entry::file(entry.path().clone(), entry.disk_name(), stamp);
        let is_touched = entry.stamp() != Some(&stamp);
        let Some(Known::File(known)) = self.inner.recall(entry.path()) else {
            if is_touched {
                self.updates.push(Update::Modify(current, None));
            }
            return;
        };
        match lookup::read(location) {
            Ok(bytes) if Revision::of(&bytes) == known => {
                if is_touched {
                    self.updates.push(match self.origin {
                        Origin::Local => Update::Modify(current, Some(known)),
                        Origin::External => Update::Touch(current),
                    });
                }
            }
            Ok(bytes) => {
                let revision = Revision::of(&bytes);
                self.inner.remember(entry.path(), Known::File(revision));
                self.updates.push(Update::Modify(current, Some(revision)));
            }
            Err(error) => {
                log::warn!("could not read {}: {error}", location.display());
                self.updates.push(Update::Modify(current, None));
            }
        }
    }

    fn list_folder(&mut self, entry: &Entry, location: &Path) {
        let listing = match fs::read_dir(location) {
            Ok(listing) => listing,
            Err(error) => {
                log::warn!("could not list {}: {error}", location.display());
                return;
            }
        };
        let mut unlisted: FxHashSet<&str> = entry.children().iter().map(Entry::name).collect();
        for item in listing {
            let item = match item {
                Ok(item) => item,
                Err(error) => {
                    log::warn!("could not list {}: {error}", location.display());
                    return;
                }
            };
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if self.inner.hidden().is_visible(&name) && !unlisted.remove(&*nfc(&name)) {
                self.deferred.extend(entry.path().descendant_on_disk(&name));
            }
        }
        self.deferred
            .extend(unlisted.into_iter().map(|name| entry.path().child(name)));
    }

    fn config(&mut self, path: &VaultPath) {
        let location = self.inner.root.join(path.as_str());
        let known = self.inner.recall(path);
        let found = match look_at(&location) {
            Found::Nothing => Some(Known::Absent),
            Found::File(_) => lookup::read(&location)
                .ok()
                .map(|bytes| Known::File(Revision::of(&bytes))),
            Found::Folder => {
                if !self.inner.forget_own_folder(path) {
                    self.config.push(path.clone());
                }
                return;
            }
            Found::Unsupported(reason) => {
                self.skipped.push(Skipped { location, reason });
                return;
            }
        };
        if let Some(found) = found {
            self.inner.remember(path, found);
        }
        if found.is_none() || found != known {
            self.config.push(path.clone());
        }
    }
}

fn apply(snapshot: &mut Snapshot, update: Update) -> Vec<Change> {
    match update {
        Update::Insert(entry) => {
            if !snapshot.insert(entry.clone()) {
                log::warn!("{} has no indexed folder", entry.path());
                return Vec::new();
            }
            let content: Vec<_> = entry.descendants().cloned().map(Change::Added).collect();
            std::iter::once(Change::Added(entry))
                .chain(content)
                .collect()
        }
        Update::Modify(entry, revision) => {
            let entry = replace_file(snapshot, entry);
            vec![Change::Modified { entry, revision }]
        }
        Update::Touch(entry) => {
            replace_file(snapshot, entry);
            Vec::new()
        }
        Update::Rename(from, to) if snapshot.relocate(&from, &to) => {
            vec![Change::Renamed { from, to }]
        }
        Update::Rename(..) => Vec::new(),
        Update::Remove(path) => match snapshot.remove(&path) {
            Some(entry) => {
                let content: Vec<_> = entry.descendants().cloned().map(Change::Removed).collect();
                std::iter::once(Change::Removed(entry))
                    .chain(content)
                    .collect()
            }
            None => Vec::new(),
        },
    }
}

/// Keeps the spelling in the index, which an earlier update of the same batch may have changed.
fn replace_file(snapshot: &mut Snapshot, entry: Entry) -> Entry {
    let path = snapshot.resolve(entry.path()).path;
    let entry = if path == *entry.path() {
        entry
    } else {
        entry.moved_to(path)
    };
    snapshot.insert(entry.clone());
    entry
}

fn look_at(location: &Path) -> Found {
    match lookup::metadata(location) {
        Ok(metadata) if metadata.is_file() => Found::File(FileStamp::new(&metadata)),
        Ok(metadata) if metadata.is_dir() => Found::Folder,
        Ok(metadata) if metadata.is_symlink() => Found::Unsupported(SkipReason::Symlink),
        Ok(_) => Found::Unsupported(SkipReason::SpecialFile),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            Found::Nothing
        }
        Err(_) => Found::Unsupported(SkipReason::Unreadable),
    }
}

/// Looks for a name that is on disk in another Unicode normalization, for file systems that treat
/// the two as different names.
fn find_decomposed(location: PathBuf, name: &str) -> (PathBuf, Found) {
    if name.is_ascii() {
        return (location, Found::Nothing);
    }
    let decomposed = location
        .parent()
        .and_then(|folder| fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .flatten()
        .find(|item| {
            item.file_name()
                .to_str()
                .is_some_and(|raw| nfc(raw) == name)
        });
    match decomposed {
        Some(item) => {
            let location = item.path();
            let found = look_at(&location);
            (location, found)
        }
        None => (location, Found::Nothing),
    }
}

fn create_real_folder(location: &Path) -> io::Result<()> {
    match fs::create_dir(location) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            if is_real_folder(location)? {
                Ok(())
            } else {
                Err(io::ErrorKind::NotADirectory.into())
            }
        }
        created => created,
    }
}

fn is_real_folder(location: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(location) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn claim(location: &Path, root: &Path) -> Result<FileLock> {
    cache::try_lock_file(location)
        .map_err(|error| Error::io(location, error))?
        .ok_or_else(|| Error::AlreadyOpen(root.to_owned()))
}

fn detect_case_rule(config: &Path) -> io::Result<CaseRule> {
    let other_spelling = config.with_file_name(config_folder().as_str().to_ascii_uppercase());
    match FileId::of_link(&other_spelling) {
        Ok(other) if other == FileId::of_link(config)? => Ok(CaseRule::Insensitive),
        Ok(_) => Ok(CaseRule::Sensitive),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(CaseRule::Sensitive),
        Err(error) => Err(error),
    }
}
