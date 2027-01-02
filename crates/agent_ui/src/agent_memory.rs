use std::collections::{HashMap, HashSet};

use async_channel::{Receiver, Sender};
use gpui::{
    App, AppContext, AsyncApp, BorrowAppContext, Context, Entity, EntityId, Global, SharedString,
    Task, WeakEntity,
};
use language::tr;
use memory::{
    AgentId, Grant,
    store::{
        self, Doubt, OpenSuggestion, Result as StoreResult, Settings, Store, StoreError, Unreviewed,
    },
};
use settings_ui::VaultConfig;
use sync_ui::VaultSync;
use vault::{Change, Vault, VaultEvent, VaultPath};
use workspace::{Followed, OpenVault, OpenVaultEvent};

use crate::agent_dialog::names;

const SWITCH: &str = ".pitaya/local.json";
const MOST_FOLDERS: usize = 100;
const AGENT_FILES: &str = ".pitaya/memory";

/// What waits for the person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inbox {
    pub suggestions: Vec<OpenSuggestion>,
    /// Without those in a doubt, whose answer counts as their review.
    pub memories: Vec<Unreviewed>,
    pub doubts: Vec<Doubt>,
}

impl Inbox {
    pub fn count(&self) -> usize {
        self.suggestions.len() + self.memories.len() + self.doubts.len()
    }

    /// The doubt that a memory is in.
    pub(crate) fn doubt_about(&self, path: &VaultPath) -> Option<&Doubt> {
        let mut doubts = self.doubts.iter();
        doubts.find(|doubt| doubt.new.path == *path || doubt.old.path == *path)
    }

    fn without_disputed(mut self) -> Self {
        let mut memories = std::mem::take(&mut self.memories);
        memories.retain(|memory| self.doubt_about(&memory.path).is_none());
        self.memories = memories;
        self
    }

    /// Everything that a change of this note can alter in the inbox.
    fn is_about(&self, path: &VaultPath) -> bool {
        let suggestions = self.suggestions.iter().map(|open| &open.suggestion.path);
        let memories = self.memories.iter().map(|memory| &memory.path);
        let doubts = self
            .doubts
            .iter()
            .flat_map(|doubt| [&doubt.new, &doubt.old]);
        suggestions
            .chain(memories)
            .chain(doubts.map(|side| &side.path))
            .any(|other| other.is_within(path))
    }
}

/// Agent memory in an open vault, as the disk has it. Agents write from processes of their own.
pub struct AgentMemory {
    open: WeakEntity<OpenVault>,
    vault: Vault,
    settings: Settings,
    inbox: Inbox,
    is_read: bool,
    problem: Option<SharedString>,
    reading_problem: Option<SharedString>,
    /// Folders that agents had until they were deleted or lost sight of. The person sees them until
    /// they change what an agent has.
    lost: Vec<VaultPath>,
    moves: Sender<Move>,
    is_settled: bool,
    _following: Task<()>,
    reading: Task<()>,
    /// The look into the settings of agents before the feature is turned off. A second one replaces it.
    pub(crate) looking: Task<()>,
    /// What turning the feature off did not take out of the settings of agents.
    left: Option<SharedString>,
}

#[derive(Default)]
struct Memories(HashMap<EntityId, Entity<AgentMemory>>);

impl Global for Memories {}

fn read(vault: &Vault) -> StoreResult<(Settings, Inbox)> {
    let settings = Settings::read(vault.location())?;
    if !settings.is_on() {
        return Ok((settings, Inbox::default()));
    }
    let store = Store::new(vault.clone());
    let inbox = Inbox {
        suggestions: store.suggestions()?,
        memories: without_replaced(store.unreviewed()?),
        doubts: store.doubts()?,
    };
    Ok((settings, inbox.without_disputed()))
}

/// What may move the folders of the settings.
enum Move {
    Event(OpenVaultEvent),
    /// Nothing that is missing comes back by itself. So a folder that went away while Pitaya was closed
    /// ends now, because what has its name later is another one.
    Settled,
}

/// Answers with the folders that agents had until now.
fn follow(vault: &Vault, change: &Move) -> StoreResult<Vec<VaultPath>> {
    match change {
        Move::Event(event) => {
            store::follow_folders(vault, |folder| match Followed::after(event, folder) {
                Followed::Same => Some(folder.clone()),
                Followed::At(path) => Some(path),
                Followed::Gone => is_only_hidden(vault, folder).then(|| folder.clone()),
            })
        }
        Move::Settled => {
            let settings = Settings::read(vault.location())?;
            let grants = settings.agents().values();
            let given: HashSet<_> = grants.flat_map(Grant::named).cloned().collect();
            let given: Vec<_> = given.into_iter().collect();
            if given
                .iter()
                .all(|folder| vault.location_of(folder).is_dir())
            {
                return Ok(Vec::new());
            }
            let missing = vault.missing_folders(&given)?;
            store::follow_folders(vault, |folder| {
                (!missing.contains(folder)).then(|| folder.clone())
            })
        }
    }
}

/// A folder whose name starts with a dot leaves the index, but not the disk, when the person hides such
/// files.
fn is_only_hidden(vault: &Vault, folder: &VaultPath) -> bool {
    folder.components().any(|name| name.starts_with('.')) && vault.location_of(folder).is_dir()
}

/// Whether a folder may have another path after the event.
fn moves_folders(event: &OpenVaultEvent) -> bool {
    match event {
        OpenVaultEvent::Moved { .. } => true,
        OpenVaultEvent::Vault(event) => match &**event {
            VaultEvent::Changed { changes, .. } => changes
                .iter()
                .any(|change| matches!(change, Change::Removed(entry) if entry.is_folder())),
            _ => false,
        },
        _ => false,
    }
}

/// The answer to a new memory counts for the ones that it took the place of, so they do not wait beside
/// it. One with an older change of its own comes back when the new one has its answer.
fn without_replaced(memories: Vec<Unreviewed>) -> Vec<Unreviewed> {
    let waiting: HashSet<_> = memories.iter().map(|memory| memory.memory.id).collect();
    let is_replaced = |memory: &Unreviewed| {
        let last = memory.changes.last();
        let main = last.and_then(|change| change.note.memory);
        main.is_some_and(|main| main != memory.memory.id && waiting.contains(&main))
    };
    let memories = memories.into_iter();
    memories.filter(|memory| !is_replaced(memory)).collect()
}

pub(crate) fn sentence(error: &impl std::fmt::Display) -> SharedString {
    let text = error.to_string();
    let mut letters = text.chars();
    let start = letters.next().into_iter().flat_map(char::to_uppercase);
    start.chain(letters).collect::<String>().into()
}

impl AgentMemory {
    /// Whoever asks first makes it.
    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let state = open.read(cx);
        let (config, vault) = (state.config().entity_id(), state.vault().clone());
        if let Some(memory) = cx.default_global::<Memories>().0.get(&config) {
            return memory.clone();
        }
        let memory = cx.new(|cx| Self::new(open, vault, cx));
        cx.default_global::<Memories>()
            .0
            .insert(config, memory.clone());
        cx.observe_release(open, move |_, cx| {
            cx.update_default_global(|memories: &mut Memories, _| memories.0.remove(&config));
        })
        .detach();
        memory
    }

    pub(crate) fn of_config(config: &Entity<VaultConfig>, cx: &App) -> Option<Entity<Self>> {
        let memories = cx.try_global::<Memories>()?;
        memories.0.get(&config.entity_id()).cloned()
    }

    fn new(open: &Entity<OpenVault>, vault: Vault, cx: &mut Context<Self>) -> Self {
        let sync = VaultSync::of(open, cx);
        cx.observe(&sync, |this, sync, cx| this.settle(&sync, cx))
            .detach();
        let (moves, moved) = async_channel::unbounded();
        let followed = vault.clone();
        let following = cx.spawn(async move |this, cx| {
            Self::follow_moves(this, followed, moved, cx).await;
        });
        cx.subscribe(open, |this, _, event, cx| {
            this.follow_event(event);
            if let OpenVaultEvent::Vault(event) = event
                && this.is_told_by(event)
            {
                this.refresh(cx);
            }
        })
        .detach();
        let mut this = Self {
            open: open.downgrade(),
            vault,
            settings: Settings::default(),
            inbox: Inbox::default(),
            is_read: false,
            problem: None,
            reading_problem: None,
            lost: Vec::new(),
            moves,
            is_settled: false,
            _following: following,
            reading: Task::ready(()),
            looking: Task::ready(()),
            left: None,
        };
        this.refresh(cx);
        this.settle(&sync, cx);
        this
    }

    /// Reads the settings again for each move, one after the other, because the next one starts where
    /// the last one ended.
    async fn follow_moves(
        this: WeakEntity<Self>,
        vault: Vault,
        moves: Receiver<Move>,
        cx: &mut AsyncApp,
    ) {
        while let Ok(change) = moves.recv().await {
            let vault = vault.clone();
            let lost = cx.background_spawn(async move { follow(&vault, &change) });
            let lost = lost.await;
            let told = this.update(cx, |this, cx| {
                match lost {
                    Ok(lost) => this.lost.extend(lost),
                    Err(error) => {
                        log::error!("the folders of agents could not be followed: {error}");
                    }
                }
                this.refresh(cx);
            });
            if told.is_err() {
                return;
            }
        }
    }

    fn follow_event(&self, event: &OpenVaultEvent) {
        if moves_folders(event) {
            self.moves.try_send(Move::Event(event.clone())).ok();
        }
    }

    fn settle(&mut self, sync: &Entity<VaultSync>, cx: &mut Context<Self>) {
        if !self.is_settled && sync.read(cx).has_every_file() {
            self.is_settled = true;
            self.moves.try_send(Move::Settled).ok();
        }
    }

    pub(crate) fn open_vault(&self) -> Option<Entity<OpenVault>> {
        self.open.upgrade()
    }

    /// For the person: the access that ended without a word of theirs.
    pub fn lost(&self) -> Option<String> {
        let folders = names(&self.lost);
        (!self.lost.is_empty()).then(|| {
            tr!(
                self.lost.len(),
                one: "Agents can no longer read {folders}, because it was deleted, or moved by \
                      another program or device.",
                other: "Agents can no longer read {folders}, because they were deleted, or moved \
                        by another program or device."
            )
        })
    }

    fn is_told_by(&self, event: &VaultEvent) -> bool {
        match event {
            VaultEvent::ConfigChanged(paths) => paths.iter().any(|path| {
                let path = path.as_str();
                SWITCH.starts_with(path)
                    || AGENT_FILES.starts_with(path)
                    || path.starts_with(AGENT_FILES)
            }),
            VaultEvent::Changed { changes, .. } if self.settings.is_on() => {
                changes.iter().any(|change| match change {
                    Change::Added(entry) | Change::Modified { entry, .. } => {
                        self.is_about(entry.path())
                    }
                    Change::Removed(entry) => self.is_about(entry.path()),
                    Change::Renamed { from, to } => self.is_about(from) || self.is_about(to),
                })
            }
            _ => false,
        }
    }

    fn is_about(&self, path: &VaultPath) -> bool {
        path.is_within(self.settings.memory_folder()) || self.inbox.is_about(path)
    }

    pub fn is_on(&self) -> bool {
        self.settings.is_on()
    }

    /// Whether the disk was asked yet. Before that nothing here is known.
    pub(crate) fn is_read(&self) -> bool {
        self.is_read
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn inbox(&self) -> &Inbox {
        &self.inbox
    }

    pub(crate) fn vault(&self) -> &Vault {
        &self.vault
    }

    /// Why the last change of the settings did not happen, or why nothing can be read.
    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref().or(self.reading_problem.as_ref())
    }

    pub(crate) fn files(&self, cx: &App) -> Option<vault::Snapshot> {
        Some(self.open.upgrade()?.read(cx).files().clone())
    }

    /// The folders that an agent can be given: those at the start of the vault, or all whose path has
    /// the text of the query.
    pub(crate) fn folders(&self, query: &str, cx: &App) -> Vec<VaultPath> {
        let Some(open) = self.open.upgrade() else {
            return Vec::new();
        };
        let query = query.to_lowercase();
        let is_found = |path: &VaultPath| match &*query {
            "" => path.components().count() == 1,
            query => path.as_str().to_lowercase().contains(query),
        };
        let memories = self.settings.memory_folder();
        let files = open.read(cx).files();
        let folders = files.entries().filter(|entry| entry.is_folder());
        let folders = folders.map(|entry| entry.path());
        let folders = folders.filter(|path| {
            !path.is_root() && !path.is_config() && !path.is_within(memories) && is_found(path)
        });
        folders.take(MOST_FOLDERS).cloned().collect()
    }

    /// The folder that somebody means by a path or a name. Nothing when there is none, or more than
    /// one.
    pub fn folder_named(&self, name: &str, cx: &App) -> Option<VaultPath> {
        let name = name.trim_matches('/').to_lowercase();
        let open = self.open.upgrade()?;
        let files = open.read(cx).files();
        let folders = files.entries().filter(|entry| entry.is_folder());
        let folders = folders.map(|entry| entry.path());
        let folders = folders.filter(|path| !path.is_root() && !path.is_config());
        let mut found = Vec::new();
        for path in folders {
            if path.as_str().to_lowercase() == name {
                return Some(path.clone());
            }
            if path.name().to_lowercase() == name {
                found.push(path);
            }
        }
        match found.as_slice() {
            [path] => Some((*path).clone()),
            _ => None,
        }
    }

    /// Reads everything again, without a wait for the news of the system.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault.clone();
        let read = cx.background_spawn(async move { read(&vault) });
        self.reading = cx.spawn(async move |this, cx| {
            let read = read.await;
            this.update(cx, |this, cx| {
                this.is_read = true;
                this.reading_problem = None;
                match read {
                    Ok(read) => (this.settings, this.inbox) = read,
                    Err(error) => {
                        log::error!("what agents wrote could not be read: {error}");
                        this.reading_problem = Some(sentence(&error));
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// For the person: agents that still have Pitaya in their settings after the feature was turned off.
    pub fn left(&self) -> Option<&SharedString> {
        self.left.as_ref().filter(|_| !self.settings.is_on())
    }

    pub(crate) fn set_left(&mut self, left: Option<SharedString>, cx: &mut Context<Self>) {
        self.left = left;
        cx.notify();
    }

    pub(crate) fn set_on(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.left = None;
        self.change_settings(
            move |vault| match is_on {
                true => store::turn_on(vault),
                false => store::turn_off(vault),
            },
            cx,
        );
    }

    /// Ends every access. Answers when nothing can be read any more.
    pub(crate) fn turn_off(&mut self, cx: &mut Context<Self>) -> Task<Result<(), SharedString>> {
        self.changed(store::turn_off, cx)
    }

    /// Turns the feature on and lets an agent in that was never there, with nothing but the memories.
    pub fn turn_on_for(&mut self, agent: AgentId, cx: &mut Context<Self>) {
        self.change_settings(
            move |vault| {
                store::turn_on(vault)?;
                let settings = Settings::read(vault.location())?;
                match settings.agents().contains_key(&agent) {
                    true => Ok(()),
                    false => store::connect(vault, &agent, &Grant::default()),
                }
            },
            cx,
        );
    }

    pub(crate) fn set_memory_folder(&mut self, folder: VaultPath, cx: &mut Context<Self>) {
        self.change_settings(move |vault| store::set_memory_folder(vault, &folder), cx);
    }

    pub(crate) fn connect(&mut self, agent: AgentId, grant: Grant, cx: &mut Context<Self>) {
        self.lost.clear();
        self.change_settings(move |vault| store::connect(vault, &agent, &grant), cx);
    }

    pub(crate) fn disconnect(&mut self, agent: AgentId, cx: &mut Context<Self>) {
        self.change_settings(move |vault| store::disconnect(vault, &agent), cx);
    }

    fn change_settings(
        &mut self,
        change: impl FnOnce(&Vault) -> StoreResult<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.changed(change, cx).detach();
    }

    fn changed(
        &mut self,
        change: impl FnOnce(&Vault) -> StoreResult<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        self.problem = None;
        let vault = self.vault.clone();
        let changed = cx.background_spawn(async move { change(&vault) });
        cx.spawn(async move |this, cx| {
            let changed = changed.await.map_err(|error| sentence(&error));
            this.update(cx, |this, cx| {
                this.problem = changed.as_ref().err().cloned();
                this.refresh(cx);
            })
            .ok();
            changed
        })
    }

    /// Answers something in the inbox. The open notes among `notes` are saved first and wait, so that
    /// what the person just typed counts too.
    pub(crate) fn answer<R: Send + 'static>(
        &mut self,
        notes: Vec<VaultPath>,
        answer: impl FnOnce(&Store) -> Result<R, StoreError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, SharedString>> {
        let answered = self.open.update(cx, |open, cx| {
            open.while_held(notes, |vault| answer(&Store::new(vault.clone())), cx)
        });
        let Ok(answered) = answered else {
            return Task::ready(Err(tr!("The vault was closed").into()));
        };
        cx.spawn(async move |this, cx| {
            let answered = answered.await.map_err(|error| sentence(&error));
            this.update(cx, Self::refresh).ok();
            answered
        })
    }
}
