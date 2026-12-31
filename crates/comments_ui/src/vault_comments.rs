use async_channel::Sender;
use futures::channel::oneshot;
use gpui::{App, AppContext, Context, Entity, EntityId, Global, Subscription, WeakEntity};
use rustc_hash::FxHashMap;
use sync_ui::VaultSync;
use vault::{Vault, VaultEvent, VaultPath};
use workspace::{Document, OpenVault, OpenVaultEvent};

use crate::{NoteComments, notices::Notices};

pub(crate) type Job = Box<dyn FnOnce(&Vault) + Send>;

/// The comments of one open vault. Their files change one after the other, in the order in which
/// the changes were asked for.
pub(crate) struct VaultComments {
    jobs: Sender<Job>,
    notes: FxHashMap<EntityId, WeakEntity<NoteComments>>,
    sync: Entity<VaultSync>,
    notices: Notices,
    /// The thread to look at once the comments of its note are there.
    wanted: Option<(VaultPath, String)>,
    _events: Subscription,
}

#[derive(Default)]
struct Vaults(FxHashMap<EntityId, Entity<VaultComments>>);

impl Global for Vaults {}

/// Comments follow the notes of every vault that opens, also while none of them shows.
pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<OpenVault>(|_, _, cx| {
        let open = cx.entity();
        cx.defer(move |cx| {
            VaultComments::of(&open, cx);
        });
    })
    .detach();
}

impl VaultComments {
    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let id = open.entity_id();
        if let Some(comments) = cx.default_global::<Vaults>().0.get(&id) {
            return comments.clone();
        }
        let vault = open.read(cx).vault().clone();
        let sync = VaultSync::of(open, cx);
        let comments = cx.new(|cx| Self::new(open, vault, sync, cx));
        cx.default_global::<Vaults>().0.insert(id, comments.clone());
        cx.observe_release(open, move |_, cx| {
            cx.default_global::<Vaults>().0.remove(&id);
        })
        .detach();
        comments
    }

    fn new(
        open: &Entity<OpenVault>,
        vault: Vault,
        sync: Entity<VaultSync>,
        cx: &mut Context<Self>,
    ) -> Self {
        let (jobs, waiting) = async_channel::unbounded::<Job>();
        cx.background_spawn(async move {
            while let Ok(job) = waiting.recv().await {
                job(&vault);
            }
        })
        .detach();
        Self {
            notices: Notices::new(open, &jobs),
            wanted: None,
            jobs,
            notes: FxHashMap::default(),
            sync,
            _events: cx.subscribe(open, |this, _, event, cx| match event {
                OpenVaultEvent::Moved { from, to } => {
                    this.follow_move(from.clone(), to.clone(), cx)
                }
                OpenVaultEvent::Vault(event) => {
                    if let VaultEvent::ConfigChanged(paths) = &**event {
                        this.follow_files(paths, cx);
                    }
                }
                _ => {}
            }),
        }
    }

    pub fn sync(&self) -> &Entity<VaultSync> {
        &self.sync
    }

    pub fn note(&self, document: &Entity<Document>) -> Option<Entity<NoteComments>> {
        self.notes.get(&document.entity_id())?.upgrade()
    }

    pub fn add_note(&mut self, document: &Entity<Document>, note: &Entity<NoteComments>) {
        self.notes.retain(|_, note| note.is_upgradable());
        self.notes.insert(document.entity_id(), note.downgrade());
    }

    /// Runs `work` in the background, after everything that was asked for before. It also runs when
    /// nobody waits for the answer.
    pub fn run<R: Send + 'static>(
        &self,
        work: impl FnOnce(&Vault) -> R + Send + 'static,
    ) -> oneshot::Receiver<R> {
        let (answer, answered) = oneshot::channel();
        let job: Job = Box::new(move |vault| {
            answer.send(work(vault)).ok();
        });
        if self.jobs.try_send(job).is_err() {
            log::error!("the comments of a closed vault cannot change");
        }
        answered
    }

    fn follow_move(&mut self, from: VaultPath, to: VaultPath, cx: &mut Context<Self>) {
        drop(self.run(move |vault| {
            if let Err(error) = comments::relocate(vault, &from, &to) {
                log::error!("the comments of {from} could not move to {to}: {error}");
            }
        }));
        self.reload(|_| true, cx);
    }

    fn follow_files(&mut self, paths: &[VaultPath], cx: &mut Context<Self>) {
        let has_changed = |note: &VaultPath| paths.iter().any(|path| comments::holds(path, note));
        self.reload(has_changed, cx);
        self.look_for_news(paths, cx);
    }

    pub(crate) fn notices(&mut self) -> &mut Notices {
        &mut self.notices
    }

    /// Shows a thread in its note, now or as soon as the note opens.
    pub fn show_thread(&mut self, note: VaultPath, thread: String, cx: &mut Context<Self>) {
        let mut open = self.notes.values().filter_map(WeakEntity::upgrade);
        match open.find(|open| open.read(cx).path(cx) == note) {
            Some(open) => cx.defer(move |cx| {
                open.update(cx, |open, cx| open.set_current(Some(thread), cx));
            }),
            None => self.wanted = Some((note, thread)),
        }
    }

    pub fn take_wanted(&mut self, note: &VaultPath) -> Option<String> {
        let (_, thread) = self.wanted.take_if(|(wanted, _)| wanted == note)?;
        Some(thread)
    }

    /// The notes read this entity, so they wait until it is not in use.
    fn reload(&mut self, is_changed: impl Fn(&VaultPath) -> bool, cx: &mut Context<Self>) {
        let notes = self.notes.values().filter_map(WeakEntity::upgrade);
        let changed: Vec<_> = notes
            .filter(|note| is_changed(&note.read(cx).path(cx)))
            .collect();
        cx.defer(move |cx| {
            for note in changed {
                note.update(cx, NoteComments::reload);
            }
        });
    }
}
