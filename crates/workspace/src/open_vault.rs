use language::tr;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

use futures::{
    FutureExt,
    channel::oneshot,
    future::{Shared, join_all, pending, select},
};
use gpui::{
    App, AppContext, AsyncApp, BackgroundExecutor, Context, Entity, EntityId, EventEmitter,
    SharedString, Subscription, Task, WeakEntity,
};
use jiff::Timestamp;
use picture_limits::PictureLoader;
use properties::{NoteEvent, NoteStamps};
use rustc_hash::FxHashMap;
use settings::{Exclusions, FilesSettings, VaultSettings};
use settings_ui::{LoadedConfig, VaultConfig};
use ui::IconName;
use vault::{Change, Error, Origin, OutsideFile, Saved, TrashId, Vault, VaultEvent, VaultPath};

use crate::{
    document::{Document, Flushed, LastWrite, OutsideDocument, Problem, SharedStamps},
    held_texts::HeldTexts,
    search_index::SearchIndex,
    storage::Storage,
};

/// When the history of the notes is tidied after the vault opened, and then how often.
const FIRST_TIDYING: Duration = Duration::from_secs(30);
const TIDYING: Duration = Duration::from_secs(60 * 60);

/// How often a vault whose folder is gone looks whether it is back.
const LOOK_AGAIN: Duration = Duration::from_secs(2);

/// How long a window that closes waits for a [`RunningChange`] of a file.
const MOST_WAITING: Duration = Duration::from_secs(5);

pub type OpenedDocument = Result<Entity<Document>, Arc<Error>>;

/// The emoji of the notes that have one.
pub type NoteIcons = Arc<FxHashMap<VaultPath, SharedString>>;

/// How a folder shows as one item in the file tree, such as a database.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderPage {
    /// The note in the folder that opens for it. The file tree lists neither the note nor the other
    /// files right in the folder.
    pub note: VaultPath,
    pub icon: IconName,
}

/// The folders that show as one item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FolderPages(Arc<FxHashMap<VaultPath, FolderPage>>);

impl FromIterator<(VaultPath, FolderPage)> for FolderPages {
    fn from_iter<T: IntoIterator<Item = (VaultPath, FolderPage)>>(pages: T) -> Self {
        Self(Arc::new(pages.into_iter().collect()))
    }
}

impl FolderPages {
    pub fn get(&self, folder: &VaultPath) -> Option<&FolderPage> {
        self.0.get(folder)
    }

    /// The folder that `note` opens for.
    pub fn folder_of(&self, note: &VaultPath) -> Option<VaultPath> {
        let folder = note.parent()?;
        (self.get(&folder)?.note == *note).then_some(folder)
    }

    /// The file that opens for `path`, which is another one for a folder that shows as one item.
    pub fn file_of<'a>(&'a self, path: &'a VaultPath) -> &'a VaultPath {
        self.get(path).map_or(path, |page| &page.note)
    }

    fn follow_move(&mut self, from: &VaultPath, to: &VaultPath) {
        let moved = |path: &VaultPath| moved_path(path, from, to).unwrap_or_else(|| path.clone());
        let pages = self.0.iter().map(|(folder, page)| {
            let note = moved(&page.note);
            let page = FolderPage { note, ..*page };
            (moved(folder), page)
        });
        *self = pages.collect();
    }
}

/// A vault that a window shows, with every note that is open in it.
pub struct OpenVault {
    vault: Vault,
    held: Option<HeldTexts>,
    held_folder: Option<PathBuf>,
    /// Waits for the folder of the vault while that is gone.
    waiting_for_folder: Option<Task<()>>,
    files: vault::Snapshot,
    documents: FxHashMap<VaultPath, WeakEntity<Document>>,
    /// Files of no vault that this window shows, by where they are.
    outside: FxHashMap<PathBuf, WeakEntity<Document>>,
    /// Keeps text that is not on disk yet, whatever happens to the views that show it.
    unsaved: FxHashMap<EntityId, Entity<Document>>,
    loading: Vec<Loading>,
    changes: Vec<AwaitedChange>,
    next_load: LoadId,
    config: Entity<VaultConfig>,
    /// Which files the tree and the search show now.
    shown_files: FilesSettings,
    exclusions: Exclusions,
    stamps: SharedStamps,
    note_icons: NoteIcons,
    folder_pages: FolderPages,
    reading_files: Task<()>,
    search: Entity<SearchIndex>,
    events: async_channel::Receiver<VaultEvent>,
    _event_loop: Task<()>,
    _tidying: Task<()>,
    _settings: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LoadId(usize);

struct Loading {
    id: LoadId,
    /// Follows the note when it moves.
    path: VaultPath,
    /// The file changed after the load began.
    is_stale: bool,
    task: Shared<Task<OpenedDocument>>,
}

#[derive(Clone, Debug)]
pub enum OpenVaultEvent {
    FilesChanged,
    Moved {
        from: VaultPath,
        to: VaultPath,
    },
    /// This app renamed or moved a file or folder, unlike sync or another program. It comes after
    /// [`Self::Moved`].
    Renamed {
        from: VaultPath,
        to: VaultPath,
    },
    /// The user moved these to the trash.
    Trashed(VaultPath),
    /// The settings exclude other files now.
    ExclusionsChanged,
    /// Notes have other icons now.
    NoteIconsChanged,
    /// Other folders show as one item now.
    FolderPagesChanged,
    /// The vault folder was moved, deleted or unmounted.
    Lost,
    /// The vault folder is where it was again.
    Found,
    /// Everything that the vault reports, once the open notes and [`OpenVault::files`] follow it.
    Vault(Arc<VaultEvent>),
}

impl EventEmitter<OpenVaultEvent> for OpenVault {}

/// A change that a window waits for before it closes, until this is dropped.
#[must_use]
pub struct RunningChange {
    has_failed: Rc<Cell<bool>>,
    _running: async_channel::Sender<()>,
}

impl RunningChange {
    /// The user decides whether the window closes without the change.
    pub fn fail(self) {
        self.has_failed.set(true);
    }
}

/// What a [`RunningChange`] can wait for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeWait {
    /// It counts as failed when that takes too long.
    Disk,
    /// It can ask the user something, so it takes as long as they need.
    User,
}

#[derive(Clone)]
struct AwaitedChange {
    name: String,
    wait: ChangeWait,
    has_failed: Rc<Cell<bool>>,
    ended: async_channel::Receiver<()>,
}

impl AwaitedChange {
    /// Its name when it failed.
    async fn finish(self, executor: BackgroundExecutor) -> Option<String> {
        // Nothing is ever sent, so this only ends when the change does.
        let ended = self.ended.recv().map(|_| true);
        let is_ended = match self.wait {
            ChangeWait::User => ended.await,
            ChangeWait::Disk => {
                let too_long = executor.timer(MOST_WAITING).map(|()| false);
                select(Box::pin(ended), Box::pin(too_long))
                    .await
                    .factor_first()
                    .0
            }
        };
        (!is_ended || self.has_failed.get()).then_some(self.name)
    }
}

/// Why [`OpenVault::while_held`] did not do what it was asked for.
#[derive(Debug, thiserror::Error)]
pub enum HeldError<E> {
    #[error("{}", tr!("“{note}” could not be saved first", note = .0))]
    Unsaved(VaultPath),
    #[error("{}", tr!("the vault was closed"))]
    Closed,
    #[error(transparent)]
    Action(E),
}

/// What opening a vault reads from disk, ready for the main thread.
pub struct LoadedVault {
    vault: Vault,
    events: async_channel::Receiver<VaultEvent>,
    config: LoadedConfig,
    id: Option<String>,
    held: Option<HeldTexts>,
    held_folder: Option<PathBuf>,
}

impl LoadedVault {
    /// Blocks, so call it from a background task.
    pub fn open(root: &Path) -> Result<Self, Error> {
        let (vault, events) = Vault::open(root)?;
        let config = LoadedConfig::read(&vault);
        if let Some(settings) = config.settings() {
            show_hidden_files(&vault, &settings.files);
        }
        let id = match vault.info() {
            Ok(info) => Some(info.id),
            Err(error) => {
                log::error!("the vault has no readable id: {error}");
                None
            }
        };
        Ok(Self {
            vault,
            events,
            config,
            id,
            held: None,
            held_folder: None,
        })
    }

    /// Brings back the texts that `folder` holds for this vault, and keeps new ones there while the
    /// vault is gone. Blocks.
    pub(crate) fn hold_texts_in(mut self, folder: &Path) -> Self {
        self.held = self.id().and_then(|id| HeldTexts::new(folder, id));
        if let Some(held) = &self.held {
            held.give_back(&self.vault);
        }
        self.held_folder = Some(folder.to_owned());
        self
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub(crate) fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }
}

impl OpenVault {
    pub fn new(loaded: LoadedVault, cx: &mut Context<Self>) -> Self {
        let LoadedVault {
            vault,
            events,
            config,
            held,
            held_folder,
            id: _,
        } = loaded;
        let files = vault.snapshot();
        let config = cx.new(|cx| VaultConfig::new(vault.clone(), config, cx));
        let settings = config.read(cx).settings.clone();
        let shown_files = settings.read(cx).get().files.clone();
        let exclusions = Exclusions::from_valid(&shown_files.exclude_patterns);
        let search = cx.new(|cx| {
            let (vault, files) = (vault.clone(), files.clone());
            SearchIndex::new(vault, files, exclusions.clone(), cx)
        });
        let receiver = events.clone();
        let event_loop = cx.spawn(async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                let handled = this.update(cx, |this, cx| {
                    this.handle_event(event, cx);
                    this.handle_waiting_events(cx);
                });
                if handled.is_err() {
                    break;
                }
            }
        });
        cx.on_release(|this, cx| {
            let vault = this.vault.clone();
            cx.background_spawn(async move { drop(vault) }).detach();
        })
        .detach();
        Self {
            vault,
            held,
            held_folder,
            waiting_for_folder: None,
            files,
            documents: FxHashMap::default(),
            outside: FxHashMap::default(),
            unsaved: FxHashMap::default(),
            loading: Vec::new(),
            changes: Vec::new(),
            next_load: LoadId(0),
            config,
            shown_files,
            exclusions,
            stamps: Rc::new(RefCell::default()),
            note_icons: NoteIcons::default(),
            folder_pages: FolderPages::default(),
            reading_files: Task::ready(()),
            search,
            events,
            _event_loop: event_loop,
            _tidying: cx.spawn(Self::tidy_history),
            _settings: cx.observe(&settings, |this, _, cx| this.follow_settings(cx)),
        }
    }

    async fn tidy_history(this: WeakEntity<Self>, cx: &mut AsyncApp) {
        let mut wait = FIRST_TIDYING;
        loop {
            cx.background_executor().timer(wait).await;
            wait = TIDYING;
            let Ok(vault) = this.read_with(cx, |this, _| this.vault.clone()) else {
                return;
            };
            let tidied = cx.background_spawn(async move { vault.tidy_history() });
            if let Err(error) = tidied.await {
                log::warn!("the history could not be tidied: {error}");
            }
        }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn files(&self) -> &vault::Snapshot {
        &self.files
    }

    /// What `.pitaya` says: the settings, the shortcuts and the themes.
    pub fn config(&self) -> &Entity<VaultConfig> {
        &self.config
    }

    pub fn settings<'a>(&self, cx: &'a App) -> &'a VaultSettings {
        self.config.read(cx).settings.read(cx).get()
    }

    /// The files that the settings keep out of the tree and the search.
    pub fn exclusions(&self) -> &Exclusions {
        &self.exclusions
    }

    pub fn search(&self) -> &Entity<SearchIndex> {
        &self.search
    }

    /// The notes of the vault with text that is not saved.
    pub fn unsaved_documents<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = &'a Entity<Document>> {
        let documents = self.unsaved.values();
        documents.filter(|document| document.read(cx).outside().is_none())
    }

    /// The same, and the files of no vault.
    pub(crate) fn all_unsaved(&self) -> impl Iterator<Item = &Entity<Document>> {
        self.unsaved.values()
    }

    /// The document of a file that is in no vault. It is saved as the notes are, and no list of the
    /// vault has it.
    pub fn open_outside(
        &mut self,
        path: PathBuf,
        cx: &mut Context<Self>,
    ) -> Task<Result<OutsideDocument, Error>> {
        let folder = self.held_folder.clone();
        cx.spawn(async move |this, cx| {
            let opening = cx.background_spawn(async move { OutsideFile::open(&path) });
            let file = opening.await?;
            let location = file.location().to_owned();
            let find = |this: &Self| {
                let document = this.outside.get(&location)?.upgrade()?;
                Some(OutsideDocument {
                    document,
                    copies: Vec::new(),
                })
            };
            let closed = |_| Error::Closed;
            if let Some(open) = this.read_with(cx, |this, _| find(this)).map_err(closed)? {
                return Ok(open);
            }
            let loading = cx.background_spawn(async move {
                let held = folder.map(|folder| HeldTexts::of_file(&folder, &file));
                Document::load_outside(file, held)
            });
            let make = loading.await?;
            this.update(cx, |this, cx| {
                if let Some(open) = find(this) {
                    return open;
                }
                let opened = make(cx);
                this.outside.retain(|_, document| document.is_upgradable());
                this.outside
                    .insert(location.clone(), opened.document.downgrade());
                cx.observe(&opened.document, |this, document, cx| {
                    this.watch_unsaved(&document, cx)
                })
                .detach();
                opened
            })
            .map_err(closed)
        })
    }

    /// The document of a note. Everyone who opens the note gets the same one.
    pub fn open_document(
        &mut self,
        path: &VaultPath,
        cx: &mut Context<Self>,
    ) -> Shared<Task<OpenedDocument>> {
        let entry = self.files.entry(path);
        let path = entry.map_or(path, |entry| entry.path()).clone();
        if let Some(document) = self.document(&path) {
            return Task::ready(Ok(document)).shared();
        }
        if let Some(loading) = self.loading.iter().find(|loading| loading.path == path) {
            return loading.task.clone();
        }
        let id = self.next_load;
        self.next_load = LoadId(id.0 + 1);
        let first_path = path.clone();
        let task = cx
            .spawn(async move |this, cx| Self::load_document(this, id, first_path, cx).await)
            .shared();
        self.loading.push(Loading {
            id,
            path,
            is_stale: false,
            task: task.clone(),
        });
        task
    }

    async fn load_document(
        this: WeakEntity<Self>,
        id: LoadId,
        mut path: VaultPath,
        cx: &mut AsyncApp,
    ) -> OpenedDocument {
        loop {
            let closed = || Arc::new(Error::NotFound(path.clone()));
            let storage = this
                .read_with(cx, |this, _| {
                    Storage::of_vault(this.vault.clone(), this.held.clone())
                })
                .map_err(|_| closed())?;
            let current = path.clone();
            let loaded = cx
                .background_spawn(async move { Document::load(&storage, &current) })
                .await;
            let moved_to = this
                .update(cx, |this, cx| {
                    this.handle_waiting_events(cx);
                    this.finish_load(id, &path, loaded, cx)
                })
                .map_err(|_| closed())?;
            match moved_to {
                LoadOutcome::Finished(document) => return document,
                LoadOutcome::Moved(new_path) => path = new_path,
            }
        }
    }

    fn finish_load(
        &mut self,
        id: LoadId,
        path: &VaultPath,
        loaded: Result<impl FnOnce(SharedStamps, &mut App) -> Entity<Document>, Error>,
        cx: &mut Context<Self>,
    ) -> LoadOutcome {
        let Some(position) = self.loading.iter().position(|loading| loading.id == id) else {
            return LoadOutcome::Finished(Err(Arc::new(Error::NotFound(path.clone()))));
        };
        let has_moved = self.loading[position].path != *path;
        if has_moved && loaded.is_err() {
            return LoadOutcome::Moved(self.loading[position].path.clone());
        }
        let loading = self.loading.swap_remove(position);
        LoadOutcome::Finished(loaded.map_err(Arc::new).map(|make| {
            let document = make(self.stamps.clone(), cx);
            document.update(cx, |document, cx| {
                if has_moved {
                    document.moved_to(loading.path.clone(), cx);
                }
                if loading.is_stale {
                    document.check_file(cx);
                }
            });
            self.documents.insert(loading.path, document.downgrade());
            cx.observe(&document, |this, document, cx| {
                this.watch_unsaved(&document, cx)
            })
            .detach();
            document
        }))
    }

    /// The document of a note that is open.
    pub(crate) fn document(&self, path: &VaultPath) -> Option<Entity<Document>> {
        self.documents.get(path)?.upgrade()
    }

    fn watch_unsaved(&mut self, document: &Entity<Document>, cx: &mut Context<Self>) {
        let was_unsaved = self.unsaved.contains_key(&document.entity_id());
        let is_unsaved = document.read(cx).is_unsaved(cx);
        if let Some(Problem::Failed(error)) = document.read(cx).problem()
            && matches!(**error, Error::RootLost(_))
        {
            self.wait_for_folder(cx);
        }
        if is_unsaved {
            self.unsaved.insert(document.entity_id(), document.clone());
        } else {
            self.unsaved.remove(&document.entity_id());
        }
        if was_unsaved != is_unsaved {
            cx.notify();
        }
    }

    /// Saves every note with unsaved text, without waiting for a pause in typing.
    pub fn save_all(&mut self, cx: &mut Context<Self>) {
        for document in self.unsaved.values().cloned().collect::<Vec<_>>() {
            document.update(cx, |document, cx| document.save(cx));
        }
    }

    /// Makes a window that closes wait for a change that is not in a document or a file yet. `name`
    /// tells the user what could not be saved.
    pub fn begin_change(&mut self, name: impl Into<String>, wait: ChangeWait) -> RunningChange {
        let (running, ended) = async_channel::bounded(1);
        let has_failed = Rc::<Cell<bool>>::default();
        self.forget_ended_changes();
        self.changes.push(AwaitedChange {
            name: name.into(),
            wait,
            has_failed: has_failed.clone(),
            ended,
        });
        RunningChange {
            has_failed,
            _running: running,
        }
    }

    pub(crate) fn forget_ended_changes(&mut self) {
        self.changes.retain(|change| !change.ended.is_closed());
    }

    /// Waits for the changes that began and returns the names of those that failed.
    pub(crate) fn finish_changes(&self, cx: &App) -> impl Future<Output = Vec<String>> + use<> {
        let executor = cx.background_executor();
        let changes = self.changes.iter().cloned();
        let ends = join_all(changes.map(|change| change.finish(executor.clone())));
        ends.map(|failed| failed.into_iter().flatten().collect())
    }

    /// Saves every note and returns the ones whose text is not in their file after that.
    pub fn flush_all(&mut self, cx: &mut Context<Self>) -> Task<Vec<(Entity<Document>, Flushed)>> {
        let flushes: Vec<_> = self
            .unsaved
            .values()
            .map(|document| {
                let flush = document.update(cx, |document, cx| document.flush(cx));
                let document = document.clone();
                async move { (document, flush.await) }
            })
            .collect();
        cx.foreground_executor().spawn(async move {
            let mut flushed = join_all(flushes).await;
            flushed.retain(|(_, flushed)| *flushed != Flushed::Saved);
            flushed
        })
    }

    /// Asks the vault for every open note whether it may change. Call it after
    /// [`Vault::set_permission`].
    pub fn follow_permission(&mut self, cx: &mut Context<Self>) {
        for document in self.open_documents_in(&[VaultPath::root()]) {
            document.update(cx, |document, cx| document.follow_permission(cx));
        }
        cx.notify();
    }

    /// Stops keeping a document whose text is safe in a draft, so that its tab can close.
    pub fn leave_to_draft(&mut self, document: &Entity<Document>) {
        self.unsaved.remove(&document.entity_id());
    }

    pub(crate) fn last_writes(&self, cx: &App) -> Vec<LastWrite> {
        self.unsaved
            .values()
            .filter_map(|document| document.read(cx).last_write(cx))
            .collect()
    }

    /// What the app writes into the notes of this vault from now on.
    pub fn set_stamps(&mut self, stamps: NoteStamps) {
        *self.stamps.borrow_mut() = stamps;
    }

    pub fn note_icons(&self) -> &NoteIcons {
        &self.note_icons
    }

    pub fn set_note_icons(&mut self, icons: NoteIcons, cx: &mut Context<Self>) {
        if self.note_icons != icons {
            self.note_icons = icons;
            cx.emit(OpenVaultEvent::NoteIconsChanged);
        }
    }

    pub fn folder_pages(&self) -> &FolderPages {
        &self.folder_pages
    }

    /// What stands for a file or folder in the file tree. The files right in a folder that shows as
    /// one item have no row of their own.
    pub(crate) fn row_of(&self, path: &VaultPath) -> VaultPath {
        let is_folder = |path| self.files.entry(path).is_some_and(vault::Entry::is_folder);
        let folder = path.parent().filter(|_| !is_folder(path));
        let folder = folder.filter(|folder| self.folder_pages.get(folder).is_some());
        folder.unwrap_or_else(|| path.clone())
    }

    pub fn set_folder_pages(&mut self, pages: FolderPages, cx: &mut Context<Self>) {
        if self.folder_pages != pages {
            self.folder_pages = pages;
            cx.emit(OpenVaultEvent::FolderPagesChanged);
        }
    }

    /// Creates a note without text, next to `path` when that is taken.
    pub fn create_note(
        &mut self,
        path: VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<Result<VaultPath, Error>> {
        let content = stamped(&self.stamps.borrow(), NoteEvent::Created, String::new());
        self.create_file(path, content.into_bytes(), cx)
    }

    /// Writes a copy of a file next to it.
    pub fn duplicate(&self, path: VaultPath, cx: &App) -> Task<Result<Saved, Error>> {
        let stamps = self.stamps.borrow().clone();
        self.run(
            move |vault| {
                vault.duplicate(&path, |bytes| match String::from_utf8(bytes) {
                    Ok(text) if path.is_markdown() => {
                        stamped(&stamps, NoteEvent::Duplicated, text).into_bytes()
                    }
                    Ok(text) => text.into_bytes(),
                    Err(error) => error.into_bytes(),
                })
            },
            cx,
        )
    }

    /// Writes a new file, with a number in its name when that is taken.
    pub fn create_file(
        &mut self,
        path: VaultPath,
        content: Vec<u8>,
        cx: &mut Context<Self>,
    ) -> Task<Result<VaultPath, Error>> {
        self.create(
            path,
            move |vault, path| Ok(vault.create(path, &content)?.path),
            cx,
        )
    }

    pub fn create_folder(
        &mut self,
        path: VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<Result<VaultPath, Error>> {
        self.create(
            path,
            |vault, path| {
                vault.create_folder(path)?;
                Ok(path.clone())
            },
            cx,
        )
    }

    /// Renames or moves a file or folder. Open notes keep their text, their undo history and their
    /// tabs.
    pub fn rename(
        &mut self,
        from: VaultPath,
        to: VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<Result<VaultPath, Error>> {
        let old = from.clone();
        let held = [from.clone()];
        let renamed = self.move_with(&held, move |vault| vault.rename(&from, &to), cx);
        cx.spawn(async move |this, cx| {
            let to = renamed.await?;
            let tell =
                |_: &mut Self, cx: &mut Context<Self>| Self::tell_renamed(old, to.clone(), cx);
            this.update(cx, tell).ok();
            Ok(to)
        })
    }

    /// Tells everyone about a rename that was made in several steps.
    pub fn tell_renamed(from: VaultPath, to: VaultPath, cx: &mut Context<Self>) {
        cx.emit(OpenVaultEvent::Renamed { from, to });
    }

    /// The same for a rename in several steps, all of them at or below `paths`.
    pub fn move_with<R: Send + 'static>(
        &mut self,
        paths: &[VaultPath],
        action: impl FnOnce(&Vault) -> Result<R, Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, Error>> {
        self.hold(self.open_documents_in(paths), action, cx)
    }

    /// Saves what is open below `path`, then moves it to `.pitaya/trash`.
    pub fn trash(
        &mut self,
        path: VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<Result<TrashId, Error>> {
        let flushes = self
            .open_documents_within(&path)
            .into_iter()
            .map(|document| document.update(cx, |document, cx| document.flush(cx)));
        let flushed = join_all(flushes.collect::<Vec<_>>());
        cx.spawn(async move |this, cx| {
            flushed.await;
            let trashed = path.clone();
            let task = this.update(cx, |this, cx| {
                let documents = this.open_documents_within(&path);
                this.hold(documents, move |vault| vault.delete(&path), cx)
            });
            let Ok(task) = task else {
                return Err(Error::NotFound(trashed));
            };
            let id = task.await?;
            this.update(cx, |_, cx| cx.emit(OpenVaultEvent::Trashed(trashed)))
                .ok();
            Ok(id)
        })
    }

    pub fn run<R: Send + 'static>(
        &self,
        action: impl FnOnce(&Vault) -> Result<R, Error> + Send + 'static,
        cx: &App,
    ) -> Task<Result<R, Error>> {
        let vault = self.vault.clone();
        cx.background_spawn(async move { action(&vault) })
    }

    /// Saves the open notes at or below `paths`, then runs `action` while none of them touches its
    /// file. For an action that writes these notes itself. Nothing runs when one cannot be saved.
    pub fn while_held<R: Send + 'static, E: Send + 'static>(
        &mut self,
        paths: Vec<VaultPath>,
        action: impl FnOnce(&Vault) -> Result<R, E> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, HeldError<E>>> {
        let flushes = self.open_documents_in(&paths).into_iter().map(|document| {
            let flush = document.update(cx, |document, cx| document.flush(cx));
            async move { (document, flush.await) }
        });
        let flushed = join_all(flushes.collect::<Vec<_>>());
        cx.spawn(async move |this, cx| {
            let flushed = flushed.await;
            let unsaved = flushed
                .iter()
                .find(|(_, flushed)| *flushed != Flushed::Saved);
            if let Some((document, _)) = unsaved {
                let path = document.read_with(cx, |document, _| document.path().clone());
                return Err(HeldError::Unsaved(path));
            }
            let held = this.update(cx, |this, cx| {
                let documents = this.open_documents_in(&paths);
                this.hold(documents, action, cx)
            });
            let Ok(held) = held else {
                return Err(HeldError::Closed);
            };
            held.await.map_err(HeldError::Action)
        })
    }

    /// Runs `action` while none of `documents` touches its file. They are released also when nobody
    /// waits for the result any more, and an action that has not begun then never does.
    fn hold<R: Send + 'static, E: Send + 'static>(
        &mut self,
        documents: Vec<Entity<Document>>,
        action: impl FnOnce(&Vault) -> Result<R, E> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, E>> {
        let paused = documents
            .iter()
            .map(|document| document.update(cx, |document, _| document.hold()));
        let paused = join_all(paused.collect::<Vec<_>>());
        let vault = self.vault.clone();
        let (sender, result) = oneshot::channel();
        cx.spawn(async move |this, cx| {
            paused.await;
            let result = match sender.is_canceled() {
                true => None,
                false => Some(cx.background_spawn(async move { action(&vault) }).await),
            };
            this.update(cx, |this, cx| this.handle_waiting_events(cx))
                .ok();
            for document in documents {
                document.update(cx, |document, cx| document.release(cx));
            }
            if let Some(result) = result {
                sender.send(result).ok();
            }
        })
        .detach();
        cx.foreground_executor().spawn(async move {
            match result.await {
                Ok(result) => result,
                // Only the end of the app drops the sender.
                Err(oneshot::Canceled) => pending().await,
            }
        })
    }

    fn open_documents_within(&self, path: &VaultPath) -> Vec<Entity<Document>> {
        self.open_documents_in(std::slice::from_ref(path))
    }

    fn open_documents_in(&self, paths: &[VaultPath]) -> Vec<Entity<Document>> {
        self.documents
            .iter()
            .filter(|(open, _)| paths.iter().any(|path| open.is_within(path)))
            .filter_map(|(_, document)| document.upgrade())
            .collect()
    }

    fn handle_waiting_events(&mut self, cx: &mut Context<Self>) {
        while let Ok(event) = self.events.try_recv() {
            self.handle_event(event, cx);
        }
    }

    fn handle_event(&mut self, event: VaultEvent, cx: &mut Context<Self>) {
        let event = Arc::new(event);
        match &*event {
            VaultEvent::Changed {
                origin,
                changes,
                snapshot,
            } => {
                self.files = snapshot.clone();
                self.documents
                    .retain(|_, document| document.is_upgradable());
                self.follow_changes(*origin, changes, cx);
                self.forget_pictures(changes, cx);
                let files = self.files.clone();
                self.search
                    .update(cx, |search, _| search.files_changed(changes.clone(), files));
                cx.emit(OpenVaultEvent::FilesChanged);
                cx.notify();
            }
            VaultEvent::ConfigChanged(paths) => {
                self.config
                    .update(cx, |config, cx| config.files_changed(paths, cx));
            }
            VaultEvent::Replaced { .. } => {}
            VaultEvent::Skipped(skipped) => {
                for skipped in skipped {
                    log::warn!("left out of the vault: {skipped:?}");
                }
            }
            VaultEvent::RootLost => self.wait_for_folder(cx),
        }
        cx.emit(OpenVaultEvent::Vault(event));
    }

    /// Whether the folder of the vault is gone, so that nothing can be saved.
    pub fn is_lost(&self) -> bool {
        self.waiting_for_folder.is_some()
    }

    fn wait_for_folder(&mut self, cx: &mut Context<Self>) {
        if self.is_lost() {
            return;
        }
        self.waiting_for_folder = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let Ok(vault) = this.read_with(cx, |this, _| this.vault.clone()) else {
                    return;
                };
                let looked = cx
                    .background_spawn(async move { vault.is_present() && vault.rescan().is_ok() });
                if looked.await {
                    break;
                }
            }
            this.update(cx, |this, cx| {
                this.handle_waiting_events(cx);
                this.waiting_for_folder = None;
                this.save_all(cx);
                cx.emit(OpenVaultEvent::Found);
            })
            .ok();
        }));
        cx.emit(OpenVaultEvent::Lost);
    }

    /// Shows and hides files as the settings say.
    fn follow_settings(&mut self, cx: &mut Context<Self>) {
        let files = self.settings(cx).files.clone();
        let before = std::mem::replace(&mut self.shown_files, files.clone());
        if before.exclude_patterns != files.exclude_patterns {
            self.exclusions = Exclusions::from_valid(&files.exclude_patterns);
            let (exclusions, files) = (self.exclusions.clone(), self.files.clone());
            self.search
                .update(cx, |search, _| search.exclude(exclusions, files));
            cx.emit(OpenVaultEvent::ExclusionsChanged);
            cx.notify();
        }
        if before.hide_hidden_files != files.hide_hidden_files {
            let vault = self.vault.clone();
            let previous = std::mem::replace(&mut self.reading_files, Task::ready(()));
            self.reading_files = cx.background_spawn(async move {
                previous.await;
                show_hidden_files(&vault, &files);
            });
        }
    }

    fn follow_changes(&mut self, origin: Origin, changes: &[Change], cx: &mut Context<Self>) {
        for change in changes {
            match change {
                Change::Renamed { from, to } => self.follow_move(from, to, cx),
                Change::Modified { entry, revision } => {
                    self.file_changed(entry.path(), *revision, cx);
                }
                Change::Added(entry) => self.file_changed(entry.path(), None, cx),
                Change::Removed(entry) => {
                    if !self.is_open(entry.path()) {
                        continue;
                    }
                    match renamed_to(entry, changes) {
                        Some(to) => self.follow_move(entry.path(), &to, cx),
                        None if origin == Origin::External
                            || self.is_read_only(entry.path(), cx) =>
                        {
                            self.file_changed(entry.path(), None, cx);
                        }
                        None => {}
                    }
                }
            }
        }
    }

    /// A picture shows as it was read once, until its file changes.
    fn forget_pictures(&self, changes: &[Change], cx: &mut Context<Self>) {
        let mut had_one = false;
        for change in changes {
            let path = match change {
                Change::Added(entry) | Change::Removed(entry) => entry.path(),
                Change::Modified { entry, .. } => entry.path(),
                Change::Renamed { from, to } => {
                    had_one |= PictureLoader::forget(&self.vault.location_of(to), cx);
                    from
                }
            };
            had_one |= PictureLoader::forget(&self.vault.location_of(path), cx);
        }
        if had_one {
            cx.refresh_windows();
        }
    }

    /// The user cannot delete such a note, so sync did when the app itself takes it away.
    fn is_read_only(&self, path: &VaultPath, cx: &App) -> bool {
        let document = self.document(path);
        document.is_some_and(|document| document.read(cx).is_read_only())
    }

    fn is_open(&self, path: &VaultPath) -> bool {
        self.documents.contains_key(path)
            || self.loading.iter().any(|loading| loading.path == *path)
    }

    fn file_changed(
        &mut self,
        path: &VaultPath,
        revision: Option<vault::Revision>,
        cx: &mut Context<Self>,
    ) {
        if let Some(document) = self.document(path) {
            document.update(cx, |document, cx| document.file_changed(revision, cx));
        }
        for loading in &mut self.loading {
            loading.is_stale |= loading.path == *path;
        }
    }

    fn follow_move(&mut self, from: &VaultPath, to: &VaultPath, cx: &mut Context<Self>) {
        for document in self.open_documents_within(from) {
            let old_path = document.read(cx).path().clone();
            let Some(new_path) = moved_path(&old_path, from, to) else {
                continue;
            };
            self.documents.remove(&old_path);
            self.documents
                .insert(new_path.clone(), document.downgrade());
            document.update(cx, |document, cx| document.moved_to(new_path, cx));
        }
        for loading in &mut self.loading {
            if let Some(new_path) = moved_path(&loading.path, from, to) {
                loading.path = new_path;
            }
        }
        let icons = self.note_icons.iter();
        let icons = icons.map(|(note, icon)| {
            let moved = moved_path(note, from, to);
            (moved.unwrap_or_else(|| note.clone()), icon.clone())
        });
        self.note_icons = Arc::new(icons.collect());
        self.folder_pages.follow_move(from, to);
        cx.emit(OpenVaultEvent::Moved {
            from: from.clone(),
            to: to.clone(),
        });
    }

    fn create(
        &mut self,
        path: VaultPath,
        make: impl Fn(&Vault, &VaultPath) -> Result<VaultPath, Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<VaultPath, Error>> {
        let vault = self.vault.clone();
        cx.spawn(async move |this, cx| {
            let created = cx
                .background_spawn(async move {
                    loop {
                        let free = vault.snapshot().available_path(&path);
                        match make(&vault, &free) {
                            Err(Error::AlreadyExists(_)) if vault.snapshot().contains(&free) => {}
                            made => return made,
                        }
                    }
                })
                .await;
            this.update(cx, |this, cx| this.handle_waiting_events(cx))
                .ok();
            created
        })
    }
}

/// The text with what the app writes into it, or as it is when that cannot be written.
fn stamped(stamps: &NoteStamps, event: NoteEvent, text: String) -> String {
    match stamps.patch(event, &text, &Timestamp::now().into()) {
        Ok(patch) if patch.is_empty() => text,
        Ok(patch) => patch.apply(&text),
        Err(error) => {
            log::debug!("a note has no creation time: {error}");
            text
        }
    }
}

/// Reads the whole tree when that changes. Blocks.
fn show_hidden_files(vault: &Vault, files: &FilesSettings) {
    if let Err(error) = vault.show_hidden_files(!files.hide_hidden_files) {
        log::error!("the list of files is not complete: {error}");
    }
}

enum LoadOutcome {
    Finished(OpenedDocument),
    Moved(VaultPath),
}

/// Another program's rename arrives as a file that went away and the same file somewhere else.
pub(crate) fn renamed_to(removed: &vault::Entry, changes: &[Change]) -> Option<VaultPath> {
    let removed = removed.stamp()?;
    changes.iter().find_map(|change| match change {
        Change::Added(added) if added.stamp()?.is_same_file(removed) => Some(added.path().clone()),
        _ => None,
    })
}

/// Where `path` is after `from` became `to`, or `None` when it was not in there.
pub fn moved_path(path: &VaultPath, from: &VaultPath, to: &VaultPath) -> Option<VaultPath> {
    if path == from {
        return Some(to.clone());
    }
    let rest = path
        .as_str()
        .strip_prefix(from.as_str())?
        .strip_prefix('/')?;
    to.resolve(rest).ok()
}
