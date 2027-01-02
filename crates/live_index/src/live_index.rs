//! One [`notes_index::Index`] for each open vault. A background task owns it, and views observe a
//! [`LiveIndex`] that has its latest snapshot.

mod follow;
mod index_query;
mod link_end;
mod missing_links;
mod note_icons;
mod note_search;

use language::tr;
use std::{rc::Rc, sync::Arc};

use async_channel::Sender;
use futures::channel::oneshot;
use gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, Global, Subscription, Task, TaskExt,
};
use notes_index::{Bookmarks, BookmarksError, INBOX, RenameReport, Snapshot};
use rustc_hash::FxHashMap;
use vault::{Change, Vault, VaultEvent, VaultPath};
use workspace::{LinkFinder, OpenVault, OpenVaultEvent};

use follow::{Update, follow};
pub use index_query::{Answered, IndexQuery};
pub use missing_links::show_missing_links;
pub use note_icons::show_note_icons;
pub use note_search::{FoundNote, NoteSearch};

language::translations!();

const BOOKMARKS: &str = ".pitaya/bookmarks.json";

/// Starts the index of every vault as soon as it opens, and lets it decide where links lead.
pub fn init(cx: &mut App) {
    cx.set_global(LinkFinder(Rc::new(link_end::find)));
    cx.observe_new::<OpenVault>(|vault, _, cx| {
        let entity = cx.entity();
        LiveIndex::start(&entity, vault, cx);
    })
    .detach();
}

/// What the notes of an open vault say about each other, as of the last saved text.
pub struct LiveIndex {
    vault: Vault,
    snapshot: Option<Snapshot>,
    revision: u64,
    bookmarks: Arc<Bookmarks>,
    events: Sender<Arc<VaultEvent>>,
    sent: usize,
    followed: usize,
    waiters: Vec<Waiter>,
    _follow: Task<()>,
    _vault_events: Subscription,
    reload: Task<()>,
    /// Bookmarks of notes in the trash, which come back with them.
    trashed: Vec<VaultPath>,
}

struct Waiter {
    sent: usize,
    answer: oneshot::Sender<Snapshot>,
}

pub enum LiveIndexEvent {
    /// The app ended during a rename the last time, and the rest of it is done now.
    RenameResumed(RenameReport),
}

impl EventEmitter<LiveIndexEvent> for LiveIndex {}

#[derive(Debug, thiserror::Error)]
#[error("{}", tr!("the index of the notes is not running"))]
pub struct IndexStopped;

#[derive(Default)]
struct Indexes(FxHashMap<EntityId, Entity<LiveIndex>>);

impl Global for Indexes {}

impl LiveIndex {
    /// The index of an open vault. Everyone who asks gets the same one.
    pub fn of(vault: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let indexes = &cx.default_global::<Indexes>().0;
        if let Some(index) = indexes.get(&vault.entity_id()) {
            return index.clone();
        }
        let open = vault.read(cx);
        let (handle, files) = (open.vault().clone(), open.files().clone());
        Self::insert(vault, handle, files, cx)
    }

    /// The index of an open vault, when it runs already.
    pub fn existing<'a>(vault: &Entity<OpenVault>, cx: &'a App) -> Option<&'a Entity<Self>> {
        cx.try_global::<Indexes>()?.0.get(&vault.entity_id())
    }

    fn start(entity: &Entity<OpenVault>, open: &OpenVault, cx: &mut App) {
        if !cx
            .default_global::<Indexes>()
            .0
            .contains_key(&entity.entity_id())
        {
            Self::insert(entity, open.vault().clone(), open.files().clone(), cx);
        }
    }

    fn insert(
        entity: &Entity<OpenVault>,
        vault: Vault,
        files: vault::Snapshot,
        cx: &mut App,
    ) -> Entity<Self> {
        let index = cx.new(|cx| Self::new(entity, vault, files, cx));
        let id = entity.entity_id();
        cx.default_global::<Indexes>().0.insert(id, index.clone());
        cx.observe_release(entity, move |_, cx| {
            cx.default_global::<Indexes>().0.remove(&id);
        })
        .detach();
        index
    }

    fn new(
        entity: &Entity<OpenVault>,
        vault: Vault,
        files: vault::Snapshot,
        cx: &mut Context<Self>,
    ) -> Self {
        let (events, received) = async_channel::unbounded();
        let (publish, updates) = async_channel::bounded(1);
        let (resumed, resumed_rename) = oneshot::channel();
        cx.background_spawn(follow(vault.clone(), files, received, publish, resumed))
            .detach();
        let follow = cx.spawn(async move |this, cx| {
            if let Ok(Some(report)) = resumed_rename.await {
                this.update(cx, |_, cx| cx.emit(LiveIndexEvent::RenameResumed(report)))
                    .ok();
            }
            while let Ok(update) = updates.recv().await {
                if this
                    .update(cx, |this, cx| this.publish(update, cx))
                    .is_err()
                {
                    return;
                }
            }
            this.update(cx, |this, _| this.waiters.clear()).ok();
        });
        let vault_events = cx.subscribe(entity, |this, _, event, cx| match event {
            OpenVaultEvent::Vault(event) => this.follow_event(event, cx),
            OpenVaultEvent::Trashed(path) => this.forget_trashed(path.clone(), cx),
            _ => {}
        });
        cx.on_release(|this, cx| {
            let vault = this.vault.clone();
            cx.background_spawn(async move { drop(vault) }).detach();
        })
        .detach();
        let mut index = Self {
            vault,
            snapshot: None,
            revision: 0,
            bookmarks: Arc::default(),
            events,
            sent: 0,
            followed: 0,
            waiters: Vec::new(),
            _follow: follow,
            _vault_events: vault_events,
            reload: Task::ready(()),
            trashed: Vec::new(),
        };
        index.reload_bookmarks(cx);
        index
    }

    /// What the index knows. Nothing until the first notes are read, a moment after the vault
    /// opens. While [`Snapshot::waiting`] is not 0, more is on its way.
    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()
    }

    /// Grows with every new snapshot.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// A snapshot that has everything that the vault reported until now.
    pub fn settled(&mut self) -> impl Future<Output = Result<Snapshot, IndexStopped>> + use<> {
        let (answer, answered) = oneshot::channel();
        if !self.events.is_closed() {
            let sent = self.sent;
            self.waiters.push(Waiter { sent, answer });
            self.answer_waiters();
        }
        async move { answered.await.map_err(|_| IndexStopped) }
    }

    fn publish(&mut self, update: Update, cx: &mut Context<Self>) {
        self.snapshot = Some(update.snapshot);
        self.followed = update.followed;
        self.revision += 1;
        self.answer_waiters();
        cx.notify();
    }

    fn answer_waiters(&mut self) {
        let Some(snapshot) = self.snapshot.as_ref().filter(|now| now.waiting() == 0) else {
            return;
        };
        let followed = self.followed;
        for waiter in self
            .waiters
            .extract_if(.., |waiter| waiter.sent <= followed)
        {
            waiter.answer.send(snapshot.clone()).ok();
        }
    }

    fn send(&mut self, event: Arc<VaultEvent>) {
        if self.events.try_send(event).is_ok() {
            self.sent += 1;
        }
    }

    fn follow_event(&mut self, event: &Arc<VaultEvent>, cx: &mut Context<Self>) {
        self.send(event.clone());
        match &**event {
            VaultEvent::Changed { changes, .. } => {
                let mut renames = Vec::new();
                let mut restored = Vec::new();
                for change in changes {
                    match change {
                        Change::Renamed { from, to } => renames.push((from.clone(), to.clone())),
                        Change::Added(entry) => {
                            let path = entry.path();
                            restored.extend(self.trashed.extract_if(.., |known| known == path));
                        }
                        Change::Removed(_) | Change::Modified { .. } => {}
                    }
                }
                if renames.is_empty() && restored.is_empty() {
                    return;
                }
                let change = move |vault: &Vault| {
                    for (from, to) in &renames {
                        Bookmarks::rename(vault, from, to)?;
                    }
                    for path in &restored {
                        Bookmarks::set(vault, path, true)?;
                    }
                    Ok(())
                };
                self.change_bookmarks(change, cx).detach_and_log_err(cx);
            }
            VaultEvent::ConfigChanged(paths) => {
                let file = VaultPath::parse(BOOKMARKS);
                if file.is_ok_and(|file| paths.iter().any(|path| file.is_within(path))) {
                    self.reload_bookmarks(cx);
                }
            }
            VaultEvent::Replaced { .. } | VaultEvent::Skipped(_) | VaultEvent::RootLost => {}
        }
    }

    fn forget_trashed(&mut self, path: VaultPath, cx: &mut Context<Self>) {
        let items = self.bookmarks.items().iter();
        let trashed = items.filter(|bookmark| bookmark.path.is_within(&path));
        let trashed: Vec<_> = trashed.map(|bookmark| bookmark.path.clone()).collect();
        if trashed.is_empty() {
            return;
        }
        self.trashed.extend(trashed);
        self.change_bookmarks(
            move |vault| Bookmarks::remove_within(vault, &path).map(drop),
            cx,
        )
        .detach_and_log_err(cx);
    }

    /// Reads the task inbox again. Call it after a change to [`INBOX`], which the vault does not
    /// report when it comes from this app.
    pub fn inbox_changed(&mut self) {
        match VaultPath::parse(INBOX) {
            Ok(inbox) => {
                let event = VaultEvent::ConfigChanged(vec![inbox]);
                self.send(Arc::new(event));
            }
            Err(error) => log::error!("the task inbox has no valid path: {error}"),
        }
    }

    pub fn bookmarks(&self) -> &Arc<Bookmarks> {
        &self.bookmarks
    }

    /// Changes the bookmarks on disk and then here.
    pub fn change_bookmarks(
        &mut self,
        change: impl FnOnce(&Vault) -> Result<(), BookmarksError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), BookmarksError>> {
        let vault = self.vault.clone();
        let changed = cx.background_spawn(async move { change(&vault) });
        cx.spawn(async move |this, cx| {
            changed.await?;
            this.update(cx, |this, cx| this.reload_bookmarks(cx)).ok();
            Ok(())
        })
    }

    fn reload_bookmarks(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let read = cx.background_spawn(async move { Bookmarks::read(&vault) });
        self.reload = cx.spawn(async move |this, cx| match read.await {
            Ok(bookmarks) => {
                this.update(cx, |this, cx| {
                    if *this.bookmarks != bookmarks {
                        this.bookmarks = Arc::new(bookmarks);
                        cx.notify();
                    }
                })
                .ok();
            }
            Err(error) => log::error!("the bookmarks could not be read: {error}"),
        });
    }
}

/// The name of a file as people see it: a note without its extension.
pub fn title(path: &VaultPath) -> &str {
    if path.is_markdown() {
        path.split_extension().0
    } else {
        path.name()
    }
}
