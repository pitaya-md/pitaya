use std::{
    collections::BTreeMap,
    mem,
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, Instant, SystemTime},
};

use async_channel::{Receiver, Sender};
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Context, Entity, EntityId, EventEmitter, Global,
    SharedString, Subscription, Task, WeakEntity, Window,
};
use jiff::Zoned;
use language::{Text, long_date, tr};
use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use settings_ui::VaultConfig;
use sync::{
    Access, ContentHash, Role, SyncPath, SyncPreferences, SyncRules, VaultId,
    wire::{EncryptionMode, Member, SubscriptionBlock, VaultOverview},
};
use sync_client::{Account, Error as ServerError, NewVault, ServerUrl, TransportError, VaultFiles};
use sync_engine::{
    Activity, ActivityKind, ChangedKey, ConflictVersions, Engine, EngineOptions,
    Error as EngineError, LiveRole, OpenNotes, Phase, Problem, Resolution, ResolveError,
    ServerHistory, Status, Sync,
    link::{self, Link, LinkError, Server},
    moved_entries, read_log,
};
use ui::IconName;
use vault::{Entry, Revision, Snapshot, Vault, VaultEvent, VaultPath};
use workspace::{AppStore, OpenVault, OpenVaultEvent, Workspace};

use crate::{
    AccountState, SyncAccount, SyncServices,
    account_lists::AccountLists,
    account_vaults::other_that_syncs,
    member_name,
    permission::{Lost, Permission, Undone, can_write, keep_access, known_access},
    sentence,
    trades::Told,
};

const UPLOADS_AT_ONCE: usize = 4;
/// How long sync stands still until an open note is on disk.
const LONGEST_SAVE: Duration = Duration::from_secs(2);
/// How long sync stands still until the server answers for a live note.
const LONGEST_ANSWER: Duration = Duration::from_secs(2);
/// The same while the server is silent. Every live note asks, and other files have to go on.
const SHORT_ANSWER: Duration = Duration::from_millis(50);
/// How long one silence counts for all notes.
const SILENCE: Duration = Duration::from_secs(10);
/// How much of the log the page shows. The dialog has all of it.
const LOG_LINES: usize = 8;
/// How much of it is read, to find what sync undid between two looks.
const LOG_LINES_READ: usize = 100;
/// How long the notice waits for more files that this person can no longer open.
const LOST_NOTICE_DELAY: Duration = Duration::from_secs(3);
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LONGEST_RETRY: Duration = Duration::from_secs(60);
/// Sync starts again by itself after its thread failed, but not more often than this in an hour.
const RESTARTS_IN_AN_HOUR: usize = 3;
const AN_HOUR: Duration = Duration::from_secs(60 * 60);
/// How long someone without access waits before the server is asked whether that changed.
const ACCESS_RETRY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
struct Syncs(FxHashMap<EntityId, Entity<VaultSync>>);

impl Global for Syncs {}

pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<OpenVault>(|open, _, cx| {
        let config = open.config().entity_id();
        VaultSync::get_or_start(&cx.entity(), config, open.vault(), cx);
    })
    .detach();
}

/// A move took something out of sync, which other devices see as a deletion.
pub(crate) struct TakenOut(pub VaultPath);

impl EventEmitter<TakenOut> for VaultSync {}

/// The person took something out of sync, which only this computer follows.
pub(crate) struct Excluded(pub VaultPath);

impl EventEmitter<Excluded> for VaultSync {}

/// What the person wrote in a note is not in it any more.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextSetAside {
    pub note: VaultPath,
    pub text: Arc<str>,
    /// Whether the history of the note has it. If not, this is said again once it does.
    pub is_kept: bool,
}

impl EventEmitter<TextSetAside> for VaultSync {}

/// Sync asks whether the others in a live note have everything that its file has. It gives the app a
/// moment, and takes silence for a no.
pub struct ReachAsked {
    pub note: VaultPath,
    pub file: Revision,
    pub answer: mpsc::Sender<()>,
}

impl EventEmitter<ReachAsked> for VaultSync {}

/// Sync of one open vault. It runs only while the vault is linked and sync is on.
pub struct VaultSync {
    vault: Vault,
    open: WeakEntity<OpenVault>,
    place: Option<(AnyWindowHandle, WeakEntity<Workspace>)>,
    link: Option<Link>,
    account: Option<Entity<SyncAccount>>,
    /// What the person wants to turn sync on with, while the folder belongs to no vault.
    chosen_account: Option<Entity<SyncAccount>>,
    /// Whether sync starts once the keychain says who the first account of the server is.
    waits_for_accounts: bool,
    run: Run,
    /// An engine that was told to stop. Only when its channel closes may another one start.
    ending: Option<Receiver<()>>,
    /// When the thread of the engine failed since the person last asked to sync.
    failures: Vec<Instant>,
    status: Status,
    conflicts: Vec<VaultPath>,
    activities: Vec<Activity>,
    details: Details,
    unsaved: Unsaved,
    _save: Task<()>,
    task: Task<()>,
    /// Why the server did not take the vault when it was turned on.
    refused: Option<SubscriptionBlock>,
    /// The folder that syncs this vault already, when the person tried to turn sync on here too.
    other_folder: Option<PathBuf>,
    /// The vault that another one took the place of since the app opened this one.
    replaced: Option<SharedString>,
    /// What the server said last about who shares the vault.
    overview: Option<Arc<VaultOverview>>,
    /// The last one from the engine. What the app asked itself is newer until this changes.
    engine_overview: Option<Arc<VaultOverview>>,
    /// What this person could change when the server was last there.
    known_access: Option<Access>,
    permission: Option<Permission>,
    /// The person knows of the changes that sync undid until then.
    told_until: SystemTime,
    /// How many of the files that this engine took away the person knows of.
    told_lost: usize,
    tell_lost: Task<()>,
    told_trades: Told,
    follow_account: Vec<Subscription>,
    _vault: [Subscription; 2],
}

enum Run {
    Off,
    /// Holds what happened in the vault since the engine began to look at it.
    Starting {
        events: Vec<VaultEvent>,
        problem: Option<StartProblem>,
    },
    Stopped(StartProblem),
    On {
        sync: Sync,
        _follow: Task<()>,
    },
}

/// What is asked from the engine for the page, one question at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Details {
    Known,
    Asked,
    AskedAndOutdated,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum StartProblem {
    SignedOut,
    AccountDeleted,
    KeysLocked,
    NoAccess,
    WaitingForKey,
    KeyLost,
    NoOfficialServer,
    Offline,
    Untrusted(SharedString),
    Plan(SubscriptionBlock),
    /// The engine failed again each time that it was started.
    KeepsFailing,
    /// Each look at the keychain can show a question of the system, so only the person looks again.
    Keychain(SharedString),
    Other(SharedString),
}

enum Request {
    Save {
        note: VaultPath,
        saved: mpsc::Sender<()>,
    },
    Reach(ReachAsked),
}

/// The notes with text that is not on disk yet, which the engine must not write to.
#[derive(Clone)]
struct Unsaved {
    notes: Arc<Mutex<FxHashSet<VaultPath>>>,
    requests: Sender<Request>,
    silent_since: Arc<Mutex<Option<Instant>>>,
}

impl OpenNotes for Unsaved {
    fn has_unsaved(&self, note: &VaultPath) -> bool {
        self.notes.lock().contains(note)
    }

    fn save(&self, note: &VaultPath) {
        let (saved, answer) = mpsc::channel();
        let request = Request::Save {
            note: note.clone(),
            saved,
        };
        let is_asked = self.requests.try_send(request).is_ok();
        if !is_asked || answer.recv_timeout(LONGEST_SAVE).is_err() {
            log::debug!("an open note was not saved for sync in time");
        }
    }

    fn has_reached_others(&self, note: &VaultPath, file: Revision) -> bool {
        let (answer, answered) = mpsc::channel();
        let request = Request::Reach(ReachAsked {
            note: note.clone(),
            file,
            answer,
        });
        if self.requests.try_send(request).is_err() {
            return false;
        }
        let mut silent_since = self.silent_since.lock();
        let is_silent = silent_since.is_some_and(|since| since.elapsed() < SILENCE);
        let limit = if is_silent {
            SHORT_ANSWER
        } else {
            LONGEST_ANSWER
        };
        match answered.recv_timeout(limit) {
            Ok(()) => {
                *silent_since = None;
                true
            }
            // A late answer still counts when sync asks again.
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if !is_silent {
                    *silent_since = Some(Instant::now());
                }
                false
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => false,
        }
    }
}

/// What the folder syncs with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteChoice {
    New { name: String, mode: EncryptionMode },
    Existing(VaultId),
}

/// The state of sync in a few words.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub text: SharedString,
    remedy: Option<Text>,
    /// What a person can report when it goes on.
    pub detail: Option<SharedString>,
    /// What it means for the person, when nothing is wrong.
    pub hint: Option<SharedString>,
    pub icon: Option<IconName>,
    pub is_working: bool,
    /// From 0 to 1, while files wait.
    pub progress: Option<f32>,
}

impl Summary {
    /// The label of what opens the page of sync, which has the whole explanation and what helps.
    pub(crate) fn remedy(&self) -> Option<Text> {
        let more = self.detail.as_ref().map(|_| tr!("See What Is Wrong…"));
        self.remedy.or(more)
    }

    fn new(text: impl Into<SharedString>, icon: IconName) -> Self {
        Self {
            remedy: None,
            text: text.into(),
            detail: None,
            hint: None,
            icon: Some(icon),
            is_working: false,
            progress: None,
        }
    }

    fn working(text: impl Into<SharedString>) -> Self {
        Self {
            remedy: None,
            text: text.into(),
            detail: None,
            hint: None,
            icon: None,
            is_working: true,
            progress: None,
        }
    }
}

impl StartProblem {
    fn of(error: LinkError) -> Self {
        match error {
            LinkError::WaitingForKey => Self::WaitingForKey,
            LinkError::KeyLost => Self::KeyLost,
            LinkError::Server(ServerError::SignedOut) => Self::SignedOut,
            LinkError::Server(ServerError::KeysLocked) => Self::KeysLocked,
            LinkError::Server(ServerError::Offline(TransportError::Untrusted(reason))) => {
                Self::Untrusted(reason.into())
            }
            LinkError::Server(ServerError::Offline(TransportError::Failed(_))) => Self::Offline,
            LinkError::Server(ServerError::PlanLimit(block)) => Self::Plan(block),
            LinkError::Server(ServerError::NoAccess(_)) => Self::NoAccess,
            LinkError::Server(error @ ServerError::Secrets(_)) => Self::Keychain(sentence(&error)),
            error => Self::Other(sentence(&error)),
        }
    }

    fn summary(&self) -> Summary {
        match self {
            Self::SignedOut => Summary {
                remedy: Some(tr!("Sign In…")),
                ..Summary::new(tr!("Sign in to sync"), IconName::TriangleWarning)
            },
            Self::AccountDeleted => Summary {
                detail: Some(tr!("Your notes stay on this computer.").into()),
                ..Summary::new(tr!("This account was deleted"), IconName::TriangleWarning)
            },
            Self::KeysLocked => Summary {
                remedy: Some(tr!("Enter Password…")),
                ..Summary::new(
                    tr!("Enter your password to sync"),
                    IconName::TriangleWarning,
                )
            },
            Self::NoAccess => Summary::new(
                tr!("No access to the vault on the server"),
                IconName::CircleWarning,
            ),
            Self::WaitingForKey => {
                Summary::new(tr!("Waiting for access"), IconName::TriangleWarning)
            }
            Self::KeyLost => Summary {
                detail: Some(
                    tr!(
                        "Nobody can open its notes on the server any more. The notes on this \
                         computer are safe. To sync them, disconnect this vault and turn on sync \
                         with a new vault."
                    )
                    .into(),
                ),
                ..Summary::new(
                    tr!("The key of this vault is lost"),
                    IconName::CircleWarning,
                )
            },
            Self::NoOfficialServer => {
                Summary::new(tr!("No sync server"), IconName::TriangleWarning)
            }
            Self::Offline => Summary {
                hint: Some(tr!("Your notes are safe on this computer.").into()),
                ..Summary::new(tr!("Offline"), IconName::CircleClose)
            },
            Self::Untrusted(reason) => Summary {
                detail: Some(
                    tr!(
                        "Your notes wait on this computer until the server proves who it is. \
                         Check the date and time of this computer and, if the server is your \
                         own, its certificate. Reason: {reason}."
                    )
                    .into(),
                ),
                ..Summary::new(tr!("The server is not trusted"), IconName::CircleWarning)
            },
            Self::Plan(block) => {
                let text = match block {
                    SubscriptionBlock::Required => tr!("Sync needs a plan"),
                    SubscriptionBlock::Expired => tr!("Your plan has expired"),
                };
                Summary::new(text, IconName::CircleWarning)
            }
            Self::KeepsFailing => Summary {
                detail: Some(
                    tr!(
                        "It failed several times in a row and does not start again by itself. \
                         Your notes are safe on this computer. Press Sync Now to try again."
                    )
                    .into(),
                ),
                ..Summary::new(tr!("Sync stopped"), IconName::CircleWarning)
            },
            Self::Keychain(problem) | Self::Other(problem) => Summary {
                detail: Some(problem.clone()),
                ..Summary::new(tr!("Sync does not work"), IconName::CircleWarning)
            },
        }
    }
}

/// What a person reads when the server refuses a change of who can see something.
pub fn sharing_problem(error: &ServerError) -> SharedString {
    let (ServerError::NoAccess(refused) | ServerError::Rejected(refused)) = error else {
        return sentence(error);
    };
    match refused.code.as_deref() {
        Some("insufficient_role") => tr!("Only the owner and admins can do this").into(),
        Some("domain_not_allowed") => tr!("This vault takes only certain email domains").into(),
        Some("group_name_taken") => tr!("Another group has this name").into(),
        Some("already_exists") => {
            tr!("This person is a member or has an invitation already").into()
        }
        Some("public_links_disabled") => tr!("This vault does not allow public links").into(),
        Some("limit_reached") => tr!("This vault has as many as the server allows").into(),
        Some("feature_disabled") => tr!("The server does not offer this").into(),
        _ => sentence(error),
    }
}

/// An engine that did not start.
struct Failed {
    problem: StartProblem,
}

impl Failed {
    /// How long to wait before the next try. Without one, only the person can help.
    fn pause(&self, next: Duration) -> Option<Duration> {
        match self.problem {
            StartProblem::NoAccess | StartProblem::Plan(_) => Some(ACCESS_RETRY),
            StartProblem::WaitingForKey
            | StartProblem::Offline
            | StartProblem::Untrusted(_)
            | StartProblem::Other(_) => Some(next),
            StartProblem::SignedOut
            | StartProblem::AccountDeleted
            | StartProblem::KeysLocked
            | StartProblem::KeyLost
            | StartProblem::NoOfficialServer
            | StartProblem::KeepsFailing
            | StartProblem::Keychain(_) => None,
        }
    }
}

impl From<LinkError> for Failed {
    fn from(error: LinkError) -> Self {
        Self {
            problem: StartProblem::of(error),
        }
    }
}

impl From<EngineError> for Failed {
    fn from(error: EngineError) -> Self {
        Self {
            problem: StartProblem::Other(sentence(&error)),
        }
    }
}

impl VaultSync {
    /// The status bar asks before the app hears of the new vault, so whoever asks first makes it.
    pub fn of(open: &Entity<OpenVault>, cx: &mut App) -> Entity<Self> {
        let state = open.read(cx);
        let (config, vault) = (state.config().entity_id(), state.vault().clone());
        Self::get_or_start(open, config, &vault, cx)
    }

    fn get_or_start(
        open: &Entity<OpenVault>,
        config: EntityId,
        vault: &Vault,
        cx: &mut App,
    ) -> Entity<Self> {
        if let Some(sync) = cx.default_global::<Syncs>().0.get(&config) {
            return sync.clone();
        }
        let vault = vault.clone();
        let sync = cx.new(|cx| Self::new(open, vault, cx));
        cx.default_global::<Syncs>().0.insert(config, sync.clone());
        cx.observe_release(open, move |_, cx| {
            cx.default_global::<Syncs>().0.remove(&config);
        })
        .detach();
        sync
    }

    pub fn of_config(config: &Entity<VaultConfig>, cx: &App) -> Option<Entity<Self>> {
        let syncs = cx.try_global::<Syncs>()?;
        syncs.0.get(&config.entity_id()).cloned()
    }

    /// The open vaults that sync with this one on the server.
    pub(crate) fn open_with(server: &ServerUrl, vault: &VaultId, cx: &App) -> Vec<Entity<Self>> {
        let syncs = cx.try_global::<Syncs>().into_iter();
        let syncs = syncs.flat_map(|syncs| syncs.0.values());
        let same = syncs.filter(|sync| {
            let sync = sync.read(cx);
            let linked = sync.link.as_ref().and_then(|link| link.vault.as_ref());
            linked == Some(vault) && sync.server(cx).as_ref() == Some(server)
        });
        same.cloned().collect()
    }

    fn new(open: &Entity<OpenVault>, vault: Vault, cx: &mut Context<Self>) -> Self {
        let subscriptions = [
            cx.observe(open, Self::follow_unsaved),
            cx.subscribe(open, |this, open, event, cx| {
                match event {
                    OpenVaultEvent::Vault(event) => this.follow_vault(event),
                    OpenVaultEvent::Moved { from, to } => {
                        this.follow_excluded(from, to, cx);
                    }
                    _ => {}
                }
                this.follow_unsaved(open, cx);
            }),
        ];
        let (requests, asked) = async_channel::unbounded::<Request>();
        let save = cx.spawn(async move |this, cx| {
            while let Ok(request) = asked.recv().await {
                let is_open = match request {
                    Request::Save { note, saved } => {
                        let done = Self::save_open(&this, &note, cx).await;
                        if saved.send(()).is_err() {
                            log::debug!("sync no longer waits for an open note");
                        }
                        done.is_ok()
                    }
                    Request::Reach(asked) => this.update(cx, |_, cx| cx.emit(asked)).is_ok(),
                };
                if !is_open {
                    return;
                }
            }
        });
        cx.on_release(|this, cx| {
            let rest = (mem::replace(&mut this.run, Run::Off), this.vault.clone());
            cx.background_spawn(async move { drop(rest) }).detach();
        })
        .detach();
        let mut this = Self {
            vault,
            open: open.downgrade(),
            place: None,
            link: None,
            account: None,
            chosen_account: None,
            waits_for_accounts: false,
            run: Run::Off,
            ending: None,
            failures: Vec::new(),
            status: Status::default(),
            conflicts: Vec::new(),
            activities: Vec::new(),
            details: Details::Known,
            unsaved: Unsaved {
                notes: Arc::default(),
                requests,
                silent_since: Arc::default(),
            },
            _save: save,
            task: Task::ready(()),
            refused: None,
            other_folder: None,
            replaced: None,
            overview: None,
            engine_overview: None,
            known_access: None,
            permission: None,
            told_until: SystemTime::now(),
            told_lost: 0,
            tell_lost: Task::ready(()),
            told_trades: Told::default(),
            follow_account: Vec::new(),
            _vault: subscriptions,
        };
        this.change_link(|_| Ok(()), cx).detach();
        this
    }

    pub(crate) fn vault_name(&self) -> String {
        let location = self.vault.location();
        let name = location.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    pub fn open_vault(&self) -> Option<Entity<OpenVault>> {
        self.open.upgrade()
    }

    /// Where the notes of this vault show.
    pub(crate) fn set_place(&mut self, window: AnyWindowHandle, workspace: WeakEntity<Workspace>) {
        self.place = Some((window, workspace));
    }

    /// Nothing until `.pitaya/sync.json` was read.
    pub fn link(&self) -> Option<&Link> {
        self.link.as_ref()
    }

    /// What syncs here, once the vault is on a server.
    pub fn linked_preferences(&self) -> Option<&SyncPreferences> {
        let link = self.link.as_ref()?;
        link.vault.as_ref().map(|_| &link.preferences)
    }

    pub fn is_linked(&self) -> bool {
        self.link.as_ref().is_some_and(|link| link.vault.is_some())
    }

    /// Whether sync has nothing left to bring here, so that a file that is missing is not on its way.
    pub fn has_every_file(&self) -> bool {
        self.link.as_ref().is_some_and(|link| {
            let is_done = self.status.phase == Phase::UpToDate && self.status.waiting.is_empty();
            link.vault.is_none() || (self.is_running() && is_done)
        })
    }

    /// Whether it is not known yet if the vault opens.
    pub(crate) fn is_opening(&self) -> bool {
        matches!(self.run, Run::Starting { problem: None, .. })
    }

    /// Whether the vault is private and its keys are closed on this computer.
    pub(crate) fn needs_password(&self) -> bool {
        match &self.run {
            Run::Stopped(problem) => *problem == StartProblem::KeysLocked,
            Run::On { .. } => matches!(
                &self.status.phase,
                Phase::Interrupted {
                    problem: Problem::KeysLocked,
                    ..
                }
            ),
            Run::Off | Run::Starting { .. } => false,
        }
    }

    pub fn is_on(&self) -> bool {
        self.link
            .as_ref()
            .is_some_and(|link| link.is_enabled && link.vault.is_some())
    }

    /// The server that the vault is on, or would be.
    pub fn server(&self, cx: &App) -> Option<ServerUrl> {
        match &self.link.as_ref()?.server {
            Server::Official => cx.global::<SyncServices>().official.clone(),
            Server::SelfHosted(server) => Some(server.clone()),
        }
    }

    pub fn account(&self) -> Option<&Entity<SyncAccount>> {
        self.account.as_ref()
    }

    /// Everyone who shares the vault. Empty until sync started.
    pub fn members(&self) -> &[Member] {
        self.overview
            .as_ref()
            .map_or(&[], |overview| &overview.members.items)
    }

    /// Whether the server takes changes to a file from this account. While that is not known, it
    /// counts as allowed.
    pub fn can_write(&self, path: &VaultPath) -> bool {
        let access = self.known_access.as_ref();
        access.is_none_or(|access| can_write(access, path.as_str()))
    }

    /// Whether a file that is missing here is missing for everyone, and not closed to this account.
    /// Nothing while that is not known, as when a shared vault never reached the server from here.
    pub fn sees_everything(&self, cx: &App) -> Option<bool> {
        if self.link.as_ref()?.vault.is_none() {
            return Some(true);
        }
        match &self.known_access {
            Some(access) => Some(access.sees_everything()),
            None => AppStore::has_full_access(self.vault.location(), cx).then_some(true),
        }
    }

    /// Has the vault and its open notes follow what this person may change.
    fn follow_access(&mut self, cx: &mut Context<Self>) {
        let root = self.vault.location();
        let linked = self.link.as_ref().and_then(|link| link.vault.as_ref());
        if let (Some(vault), Some(overview)) = (linked, &self.overview)
            && self.known_access.as_ref() != Some(&overview.access)
        {
            self.known_access = Some(overview.access.clone());
            keep_access(root, vault, &overview.access, cx);
        }
        let access = self.known_access.clone();
        let preferences = self.linked_preferences().cloned();
        let permission = access
            .zip(preferences)
            .map(|(access, preferences)| Permission {
                access,
                preferences,
            });
        if self.permission == permission {
            return;
        }
        self.permission.clone_from(&permission);
        Permission::apply(permission, &self.vault);
        self.open
            .update(cx, |open, cx| open.follow_permission(cx))
            .ok();
    }

    /// Has the app know whether it may change notes while the vault is not open. What it knew stays
    /// until the server says something else.
    fn keep_full_access(&self, cx: &mut Context<Self>) {
        let is_refused = match &self.run {
            Run::Starting { problem, .. } => problem.as_ref() == Some(&StartProblem::NoAccess),
            Run::Stopped(problem) => *problem == StartProblem::NoAccess,
            Run::On { .. } => matches!(
                &self.status.phase,
                Phase::Interrupted {
                    problem: Problem::NoAccess,
                    ..
                }
            ),
            Run::Off => false,
        };
        let has_full_access = match &self.overview {
            _ if !self.is_linked() => true,
            _ if is_refused => false,
            Some(overview) => overview.access == Access::Full,
            None => return,
        };
        AppStore::set_full_access(self.vault.location(), has_full_access, cx);
    }

    /// Who shares the vault, and how. Nothing until sync started.
    pub fn overview(&self) -> Option<&VaultOverview> {
        self.overview.as_deref()
    }

    /// The vault on the server, while sync runs. Its methods block.
    pub fn files(&self) -> Option<VaultFiles> {
        match &self.run {
            Run::On { sync, .. } => Some(sync.files().clone()),
            Run::Off | Run::Starting { .. } | Run::Stopped(_) => None,
        }
    }

    /// What the server has of a file, when nothing about it is on its way. Nothing while sync is off
    /// or paused, and for a file that stays out of sync.
    pub fn settled_content(&self, path: SyncPath, cx: &App) -> Task<Option<ContentHash>> {
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(None);
        };
        let content = sync.run(move |engine| engine.settled_content(&path));
        cx.background_spawn(async move { content.recv().await.ok().flatten() })
    }

    /// Lets several people edit a note at once, when the server can do that and has exactly this text
    /// of it. Until [`VaultSync::set_live_role`] says otherwise, sync leaves the file alone.
    pub fn begin_live(
        &self,
        path: SyncPath,
        text: ContentHash,
        cx: &App,
    ) -> Task<Option<VaultFiles>> {
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(None);
        };
        let files = sync.files().clone();
        let has_begun = sync.run(move |engine| {
            if engine.settled_content(&path) != Some(text) {
                return false;
            }
            match engine.capabilities() {
                Ok(server) if server.collab => {}
                Ok(_) => return false,
                Err(error) => {
                    log::warn!("the server does not say whether notes can be live: {error}");
                    return false;
                }
            }
            let begun = engine.set_live_role(&path, Some(LiveRole::Waiting));
            let begun =
                begun.inspect_err(|error| log::error!("{path:?} is not shared live: {error}"));
            begun.is_ok()
        });
        cx.background_spawn(async move { has_begun.recv().await.ok()?.then_some(files) })
    }

    /// Says what sync does with the file of a note that several people edit. The task ends when sync
    /// knows it.
    pub fn set_live_role(&self, path: SyncPath, role: Option<LiveRole>, cx: &App) -> Task<()> {
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(());
        };
        let done = sync.run(move |engine| {
            if let Err(error) = engine.set_live_role(&path, role) {
                log::error!("sync does not know who keeps {path:?}: {error}");
            }
        });
        cx.background_spawn(async move { done.recv().await.unwrap_or_default() })
    }

    /// Tells sync that the text of the others takes the place of the file, before it learns who keeps
    /// the file.
    pub fn adopt_shared(&self, path: SyncPath, shared: String) {
        let Run::On { sync, .. } = &self.run else {
            return;
        };
        sync.run(move |engine| {
            if let Err(error) = engine.adopt_shared(&path, &shared) {
                log::error!("{path:?} is not merged with the shared text: {error}");
            }
        });
    }

    /// Tells sync which lines the shared text of a note had while this computer was away from the
    /// others, and the most copies of each one, before it learns who keeps the file.
    pub fn hear_missed(&self, path: SyncPath, lines: BTreeMap<String, usize>) {
        if let Run::On { sync, .. } = &self.run {
            sync.run(move |engine| engine.hear_missed(&path, &lines));
        }
    }

    /// Tells sync which texts a shared note had here, before it learns that the sharing ended.
    pub fn hear_held(&self, path: SyncPath, texts: Vec<ContentHash>) {
        if let Run::On { sync, .. } = &self.run {
            sync.run(move |engine| engine.hear_held(&path, texts));
        }
    }

    /// Whether someone changed a shared note on the server as a file, while this computer was away
    /// from the others. `shared` is the text that they had. Without an answer it counts as no.
    pub fn has_left_shared(&self, path: SyncPath, shared: String, cx: &App) -> Task<bool> {
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(false);
        };
        let answer = sync.run(move |engine| {
            let answer = engine.has_left_shared(&path, &shared);
            answer.unwrap_or_else(|error| {
                log::warn!("{path:?} was not compared with the shared text: {error}");
                false
            })
        });
        cx.background_spawn(async move { answer.recv().await.unwrap_or_default() })
    }

    /// Whether the file on the server came after the text that others shared. Without an answer it
    /// counts as no, because then both are merged.
    pub fn is_file_newer_than_shared(
        &self,
        path: SyncPath,
        shared: String,
        cx: &App,
    ) -> Task<bool> {
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(false);
        };
        let answer = sync.run(move |engine| {
            let answer = engine.is_file_newer_than_shared(&path, &shared);
            answer.unwrap_or_else(|error| {
                log::warn!("the versions of {path:?} do not tell which text is newer: {error}");
                false
            })
        });
        cx.background_spawn(async move { answer.recv().await.unwrap_or_default() })
    }

    /// Whether the server knows every new name.
    pub fn knows_names(&self, cx: &App) -> Task<bool> {
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(false);
        };
        let is_renaming = sync.run(|engine| engine.is_renaming());
        cx.background_spawn(async move { is_renaming.recv().await == Ok(false) })
    }

    /// Whether sync reaches the server.
    pub fn is_online(&self) -> bool {
        self.is_running()
            && !matches!(
                self.status.phase,
                Phase::Paused | Phase::Interrupted { .. } | Phase::Starting
            )
    }

    /// Changes who may open a path. The server moves a rule with the files that it belongs to, but not
    /// to a path that has a rule already, so a new one waits until the server knows every new name.
    pub fn change_access<R: Send + 'static>(
        &mut self,
        change: impl FnOnce(&VaultFiles) -> Result<R, ServerError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, SharedString>> {
        const OFF: Text = tr!("Sync is off");
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(Err(OFF.into()));
        };
        let is_renaming = sync.run(|engine| engine.is_renaming());
        cx.spawn(async move |this, cx| {
            let is_renaming = is_renaming.recv().await.map_err(|_| OFF)?;
            if is_renaming {
                return Err(tr!(
                    "Something has a new name and the server does not know yet. Try again when \
                     sync is done."
                )
                .into());
            }
            let changed = this.update(cx, |this, cx| this.change_sharing(change, cx));
            changed.map_err(|_| OFF)?.await
        })
    }

    /// Changes who shares the vault, and reads again who does.
    pub fn change_sharing<R: Send + 'static>(
        &mut self,
        change: impl FnOnce(&VaultFiles) -> Result<R, ServerError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, SharedString>> {
        let Some(files) = self.files() else {
            return Task::ready(Err(tr!("Sync is off").into()));
        };
        let vault = files.vault().clone();
        let work = cx.background_spawn(async move {
            let changed = change(&files);
            (changed, files.overview())
        });
        cx.spawn(async move |this, cx| {
            let (changed, overview) = work.await;
            this.update(cx, |this, cx| {
                match overview {
                    Ok(overview) => this.take_overview(&vault, overview, cx),
                    Err(error) => log::warn!("cannot tell who shares the vault: {error}"),
                }
                if let Run::On { sync, .. } = &this.run {
                    drop(sync.run(Engine::people_changed));
                }
            })
            .ok();
            changed.map_err(|error| sharing_problem(&error))
        })
    }

    /// Accepts another key of a member, after a person compared the fingerprint.
    pub fn trust_key(&self, changed: ChangedKey) {
        if let Run::On { sync, .. } = &self.run {
            drop(sync.run(move |engine| {
                if let Err(error) = engine.trust_key(&changed.member, &changed.offered) {
                    log::error!("could not trust the key of a member: {error}");
                }
            }));
        }
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub(crate) fn server_history(&self) -> Option<ServerHistory> {
        match &self.run {
            Run::On { sync, .. } => Some(sync.history().clone()),
            Run::Off | Run::Starting { .. } | Run::Stopped(_) => None,
        }
    }

    pub fn conflicts(&self) -> &[VaultPath] {
        &self.conflicts
    }

    /// The latest of the log, the newest first.
    pub fn activities(&self) -> &[Activity] {
        &self.activities
    }

    /// The whole log, the newest first, whether sync runs or not.
    pub fn read_log(&self, cx: &App) -> Task<Result<Vec<Activity>, SharedString>> {
        let vault = self.vault.clone();
        cx.background_spawn(async move { read_log(&vault).map_err(|error| sentence(&error)) })
    }

    /// What [`Self::remember`] kept under a name on this computer.
    pub fn remembered(
        &self,
        name: &'static str,
        cx: &App,
    ) -> Task<Result<Option<String>, SharedString>> {
        const OFF: Text = tr!("Sync is off");
        let Run::On { sync, .. } = &self.run else {
            return Task::ready(Err(OFF.into()));
        };
        let value = sync.run(move |engine| engine.remembered(name));
        cx.background_spawn(async move {
            let value = value.recv().await.map_err(|_| OFF)?;
            value.map_err(|error| sentence(&error))
        })
    }

    /// Keeps something about the vault on the server, on this computer only.
    pub fn remember(&self, name: &'static str, value: String) {
        if let Run::On { sync, .. } = &self.run {
            drop(sync.run(move |engine| {
                if let Err(error) = engine.remember(name, &value) {
                    log::error!("could not keep the state of {name}: {error}");
                }
            }));
        }
    }

    /// Set while the server refuses the vault because of the plan of the account.
    pub(crate) fn plan_block(&self) -> Option<SubscriptionBlock> {
        match &self.run {
            Run::Stopped(StartProblem::Plan(block))
            | Run::Starting {
                problem: Some(StartProblem::Plan(block)),
                ..
            } => Some(*block),
            Run::On { .. } => match &self.status.phase {
                Phase::Interrupted {
                    problem: Problem::Plan(block),
                    ..
                } => Some(*block),
                _ => None,
            },
            Run::Off => self.refused,
            Run::Starting { .. } | Run::Stopped(_) => None,
        }
    }

    pub fn is_running(&self) -> bool {
        matches!(self.run, Run::On { .. })
    }

    pub fn is_paused(&self) -> bool {
        self.status.phase == Phase::Paused
    }

    /// Whether the person owns the vault, so that it takes their space.
    pub(crate) fn is_own(&self) -> bool {
        let overview = self.overview.as_ref();
        overview.is_some_and(|overview| overview.role == Role::Owner)
    }

    /// Whether this folder and the server have the same, with nothing left to do or to decide.
    pub(crate) fn is_settled(&self) -> bool {
        let status = &self.status;
        self.is_running()
            && status.phase == Phase::UpToDate
            && status.pending == 0
            && status.conflicts == 0
            && status.waiting.is_empty()
            && status.held.is_empty()
    }

    /// Only for the owner. A vault of a team stays with the team.
    pub(crate) fn can_change_protection(&self) -> bool {
        let overview = self.overview.as_ref();
        self.is_own()
            && self.is_running()
            && overview.is_some_and(|known| known.team.is_none() && known.encryption_mode.is_some())
    }

    /// The vault that still is on the server after another one took its place, once that has all.
    pub(crate) fn replaced(&self) -> Option<&SharedString> {
        self.replaced.as_ref().filter(|_| self.is_settled())
    }

    /// Whose space the vault takes, when it is someone else's.
    pub(crate) fn owner_of_space(&self) -> Option<&Member> {
        let mut members = self.members().iter().filter(|_| !self.is_own());
        members.find(|member| member.role == Role::Owner)
    }

    /// Whether files wait because the vault has no space left on the server.
    pub(crate) fn is_full(&self) -> bool {
        self.is_running() && self.status.is_full
    }

    /// Nothing while the vault is not linked.
    pub fn summary(&self) -> Option<Summary> {
        match &self.run {
            Run::Stopped(problem) => Some(problem.summary()),
            Run::Off if self.is_linked() && self.other_folder.is_some() => Some(Summary {
                detail: self.other_folder_text().map(Into::into),
                ..Summary::new(tr!("Not syncing in this folder"), IconName::TriangleWarning)
            }),
            Run::Off => self
                .is_linked()
                .then(|| Summary::new(tr!("Sync is off"), IconName::Minus)),
            Run::Starting { problem, .. } => Some(match problem {
                Some(problem) => problem.summary(),
                None => Summary::working(tr!("Connecting…")),
            }),
            Run::On { .. } => Some(self.running_summary()),
        }
    }

    /// What is missing on either side and when nothing was, for a person who cannot see it on the
    /// page of sync.
    pub(crate) fn news(&self) -> Vec<SharedString> {
        if !self.is_running() {
            return Vec::new();
        }
        let count = self.status.pending;
        let missing = (count > 0).then(|| {
            tr!(count, one: "{count} file waits to sync", other: "{count} files wait to sync")
                .into()
        });
        missing.into_iter().chain(self.last_synced()).collect()
    }

    /// When nothing was missing for the last time. The engine does not count what cannot sync and
    /// what needs a decision, so with these the time would promise too much.
    pub(crate) fn last_synced(&self) -> Option<SharedString> {
        let status = &self.status;
        let is_whole = status.waiting.is_empty() && status.conflicts == 0;
        let at = status
            .last_synced
            .filter(|_| is_whole && self.is_running())?;
        let at = Zoned::try_from(at).ok()?;
        let time = at.strftime("%H:%M");
        let text = match at.date() == Zoned::now().date() {
            true => tr!("Last in sync today at {time}"),
            false => {
                let day = long_date(at.month().unsigned_abs(), at.day().unsigned_abs());
                tr!("Last in sync on {day} at {time}")
            }
        };
        Some(text.into())
    }

    /// Whether sync goes on only later, or when the person wants it to.
    pub(crate) fn is_held_up(&self) -> bool {
        let phase = &self.status.phase;
        self.is_running() && matches!(phase, Phase::Interrupted { .. } | Phase::Paused)
    }

    /// Files that wait until sync goes on, with how many there are in all.
    pub(crate) fn held_up(&self) -> (&[String], usize) {
        match self.is_held_up() {
            true => (&self.status.next, self.status.pending),
            false => (&[], 0),
        }
    }

    fn running_summary(&self) -> Summary {
        let Status { pending, done, .. } = self.status;
        match &self.status.phase {
            Phase::Interrupted {
                problem: Problem::Busy,
                until,
            } => Summary {
                hint: Some(tr!("Your changes are safe on this computer and go up then.").into()),
                ..Summary::new(
                    tr!(
                        "The server asks to wait until {until}",
                        until = clock_time(*until)
                    ),
                    IconName::CircleInfo,
                )
            },
            Phase::Interrupted { problem, .. } => problem_summary(problem),
            Phase::Paused => Summary::new(tr!("Sync is paused"), IconName::Minus),
            Phase::Starting => Summary::working(tr!("Connecting…")),
            Phase::Syncing if pending > 0 => Summary {
                progress: Some(done as f32 / (done + pending) as f32),
                ..Summary::working(tr!(
                    "Syncing {number} of {all}",
                    number = done + 1,
                    all = done + pending
                ))
            },
            Phase::Syncing => Summary::working(tr!("Syncing…")),
            Phase::UpToDate if self.status.conflicts > 0 => {
                let conflicts = self.status.conflicts;
                let text = tr!(
                    conflicts,
                    one: "{conflicts} note needs a decision",
                    other: "{conflicts} notes need a decision",
                );
                Summary::new(text, IconName::TriangleWarning)
            }
            Phase::UpToDate if self.status.is_full => Summary {
                detail: Some(match self.owner_of_space() {
                    Some(owner) => tr!(
                        "What you write waits on this computer until {owner} frees up space.",
                        owner = member_name(owner)
                    )
                    .into(),
                    None => {
                        tr!("What does not fit waits on this computer. The rest still arrives.")
                            .into()
                    }
                }),
                remedy: Some(tr!("See What Waits…")),
                ..Summary::new(
                    tr!("The vault is full on the server"),
                    IconName::TriangleWarning,
                )
            },
            Phase::UpToDate if !self.status.waiting.is_empty() => {
                let waiting = self.status.waiting.len();
                let text = tr!(
                    waiting,
                    one: "{waiting} file cannot sync",
                    other: "{waiting} files cannot sync",
                );
                Summary {
                    remedy: Some(tr!("See Why…")),
                    ..Summary::new(text, IconName::TriangleWarning)
                }
            }
            Phase::UpToDate => Summary::new(tr!("Synced"), IconName::CircleCheck),
        }
    }

    /// Links the vault and starts to sync. Files that are in both are merged.
    pub fn turn_on(
        &mut self,
        remote: RemoteChoice,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let Some((link, account)) = self.link.as_ref().zip(self.account.as_ref()) else {
            return Task::ready(Err(tr!("There is no sync server").into()));
        };
        let server = link.server.clone();
        let client = account.read(cx).client().clone();
        self.change_link(
            move |vault| {
                match remote {
                    RemoteChoice::New { name, mode } => {
                        if let Err(error) = link::create(vault, &client, &server, &name, mode, None)
                        {
                            link::unlink(vault)?;
                            return Err(error);
                        }
                    }
                    RemoteChoice::Existing(id) => {
                        link::join(vault, &client, &server, &id)?;
                    }
                }
                Ok(())
            },
            cx,
        )
    }

    /// Links the folder to a new vault, and sends everything there.
    pub(crate) fn replace_vault(
        &mut self,
        from: VaultId,
        id: VaultId,
        name: String,
        mode: EncryptionMode,
        old_name: SharedString,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let Some(account) = &self.account else {
            return Task::ready(Err(tr!("There is no sync server").into()));
        };
        let client = account.read(cx).client().clone();
        let replaced = self.change_link(
            move |vault| {
                let new = NewVault {
                    id: &id,
                    name: &name,
                    encryption_mode: mode,
                    team: None,
                };
                link::replace(vault, &client, &from, &new)
            },
            cx,
        );
        cx.spawn(async move |this, cx| {
            replaced.await?;
            this.update(cx, |this, cx| {
                this.replaced = Some(old_name);
                cx.notify();
            })
            .ok();
            Ok(())
        })
    }

    /// Turns sync of a linked vault off or on again. The link stays.
    pub fn set_on(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.other_folder = None;
        let linked = self.link.as_ref().and_then(|link| link.vault.clone());
        let linked = self.server(cx).zip(linked).filter(|_| is_on);
        let Some(linked) = linked else {
            if !is_on {
                self.leave(cx);
            }
            return self.change_link_or_log(move |vault| link::set_enabled(vault, is_on), cx);
        };
        let other = other_that_syncs(self.vault.location(), linked, cx);
        cx.spawn(async move |this, cx| {
            let other = other.await;
            this.update(cx, |this, cx| {
                this.other_folder = other;
                if this.other_folder.is_none() {
                    this.change_link_or_log(|vault| link::set_enabled(vault, true), cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Two folders that sync the same vault would be one device to the server, and each would take
    /// the changes of the other for its own.
    pub fn other_folder(&self) -> Option<&Path> {
        self.other_folder.as_deref()
    }

    /// Why sync is off here, and what helps.
    pub(crate) fn other_folder_text(&self) -> Option<String> {
        let folder = self.other_folder()?.display();
        Some(tr!(
            "Already syncs with another folder here: {folder}. Turn sync off there first."
        ))
    }

    /// Turns sync off where a folder comes back that this computer had forgotten, or a copy of one.
    fn give_way(&mut self, other: PathBuf, cx: &mut Context<Self>) {
        log::warn!("sync is off, because another folder syncs the same vault");
        self.leave(cx);
        self.other_folder = Some(other);
        self.change_link_or_log(|vault| link::set_enabled(vault, false), cx);
    }

    /// Ends the link. Every file stays, here and on the server.
    pub fn unlink(&mut self, cx: &mut Context<Self>) {
        self.replaced = None;
        self.other_folder = None;
        self.leave(cx);
        self.change_link_or_log(link::unlink, cx);
    }

    /// Chooses the server for a vault that is not linked.
    pub fn choose_server(&mut self, server: Server, cx: &mut Context<Self>) {
        if !self.is_linked() {
            self.change_link_or_log(move |vault| link::change_server(vault, &server), cx);
        }
    }

    pub fn set_preferences(&mut self, preferences: SyncPreferences, cx: &mut Context<Self>) {
        if let Run::On { sync, .. } = &self.run {
            let preferences = preferences.clone();
            drop(sync.run(move |engine| {
                if let Err(error) = engine.set_preferences(preferences) {
                    log::error!("could not change what syncs: {error}");
                }
            }));
        } else {
            // An engine that starts now read the preferences before this change.
            self.stop();
        }
        if let Some(link) = &mut self.link {
            link.preferences = preferences.clone();
            cx.notify();
        }
        self.change_link_or_log(move |vault| link::set_preferences(vault, &preferences), cx);
    }

    /// The engine does the same as soon as it hears of the rename. This keeps it.
    fn follow_excluded(&mut self, from: &VaultPath, to: &VaultPath, cx: &mut Context<Self>) {
        let (Some(link), Some(open)) = (&self.link, self.open.upgrade()) else {
            return;
        };
        if link.preferences.excluded_paths.is_empty() {
            return;
        }
        let entries = moved_entries(open.read(cx).files(), to);
        let moved = || {
            entries
                .iter()
                .map(|(rest, is_folder)| (rest.as_str(), *is_folder))
        };
        let known = SyncRules::new(link.preferences.clone());
        let mut preferences = link.preferences.clone();
        let has_changed = preferences.follow_move(from.as_str(), to.as_str(), moved());
        let rules = SyncRules::new(preferences.clone());
        let is_taken_out = self.is_on()
            && moved().any(|(rest, _)| {
                !known.excludes_path(&format!("{from}{rest}"))
                    && rules.excludes_path(&format!("{to}{rest}"))
            });
        if has_changed {
            self.set_preferences(preferences, cx);
        }
        if is_taken_out {
            cx.emit(TakenOut(to.clone()));
        }
    }

    /// Keeps a file or folder of the vault out of sync.
    pub fn exclude(&mut self, path: &str, cx: &mut Context<Self>) {
        let (Some(link), Ok(path)) = (&self.link, VaultPath::parse(path)) else {
            return;
        };
        let files = self.local_files(cx);
        let entry = files.as_ref().and_then(|files| files.entry(&path));
        let is_folder = entry.is_none_or(Entry::is_folder);
        let mut preferences = link.preferences.clone();
        preferences.exclude(path.as_str(), is_folder);
        self.set_preferences(preferences, cx);
        cx.emit(Excluded(path));
    }

    /// What the vault holds now.
    pub(crate) fn local_files(&self, cx: &App) -> Option<Snapshot> {
        Some(self.open.upgrade()?.read(cx).files().clone())
    }

    pub fn toggle_paused(&mut self, _: &mut Context<Self>) {
        if let Run::On { sync, .. } = &self.run {
            if self.is_paused() {
                sync.resume();
            } else {
                sync.pause();
            }
        }
    }

    /// Asks the server again when the plan of the account kept the vault or its files out.
    fn look_at_plan_again(&mut self, cx: &mut Context<Self>) {
        if self.plan_block().is_some() || self.is_full() {
            self.refused = None;
            self.sync_now(cx);
            cx.notify();
        }
    }

    pub(crate) fn all_look_at_plan_again(cx: &mut App) {
        let syncs = &cx.default_global::<Syncs>().0;
        for sync in syncs.values().cloned().collect::<Vec<_>>() {
            sync.update(cx, Self::look_at_plan_again);
        }
    }

    pub fn sync_now(&mut self, cx: &mut Context<Self>) {
        match &self.run {
            Run::On { sync, .. } => sync.sync_now(),
            Run::Starting { .. } | Run::Stopped(_) => {
                self.failures.clear();
                self.stop();
                self.start(cx);
            }
            Run::Off => {}
        }
    }

    /// Decides a conflict.
    pub fn resolve(
        &mut self,
        note: VaultPath,
        resolution: Resolution,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        self.ask_saved(move |engine| engine.resolve(&note, resolution), cx)
    }

    /// Both versions of a note that waits for a decision.
    pub(crate) fn conflict_versions(
        &mut self,
        note: VaultPath,
        cx: &mut Context<Self>,
    ) -> Task<Result<ConflictVersions, SharedString>> {
        self.ask_saved(move |engine| engine.conflict_versions(&note), cx)
    }

    /// Asks the engine about a conflict. Text that is not saved yet is saved first.
    fn ask_saved<R: Send + 'static>(
        &mut self,
        ask: impl FnOnce(&mut Engine) -> Result<R, ResolveError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R, SharedString>> {
        let saved = self
            .open
            .update(cx, |open, cx| open.flush_all(cx))
            .unwrap_or_else(|_| Task::ready(Vec::new()));
        cx.spawn(async move |this, cx| {
            let off = || Err(tr!("Sync is off").into());
            saved.await;
            let answer = this.update(cx, |this, cx| {
                if let Some(open) = this.open.upgrade() {
                    this.follow_unsaved(open, cx);
                }
                let Run::On { sync, .. } = &this.run else {
                    return None;
                };
                Some(sync.run(ask))
            });
            let Ok(Some(answer)) = answer else {
                return off();
            };
            match answer.recv().await {
                Ok(result) => result.map_err(|error| sentence(&error)),
                Err(_) => off(),
            }
        })
    }

    /// Shows something of the vault in its window, and brings that to the front.
    pub(crate) fn show_in_window(
        this: &Entity<Self>,
        show: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
        cx: &mut App,
    ) {
        let Some((window, workspace)) = this.read(cx).place.clone() else {
            return;
        };
        let shown = window.update(cx, |_, window, cx| {
            window.activate_window();
            workspace.update(cx, |workspace, cx| show(workspace, window, cx))
        });
        if !matches!(shown, Ok(Ok(()))) {
            log::warn!("the window of the vault is gone");
        }
    }

    fn change_link_or_log(
        &mut self,
        change: impl FnOnce(&Vault) -> Result<(), LinkError> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let change = self.change_link(change, cx);
        cx.spawn(async move |_, _| {
            if let Err(error) = change.await {
                log::error!("could not change the sync settings of the vault: {error}");
            }
        })
        .detach();
    }

    /// Changes `.pitaya/sync.json` and does what it says then.
    pub(crate) fn change_link(
        &mut self,
        change: impl FnOnce(&Vault) -> Result<(), LinkError> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), SharedString>> {
        let vault = self.vault.clone();
        let work = cx.background_spawn(async move {
            let changed = change(&vault);
            let link = link::read(&vault);
            (changed, link)
        });
        cx.spawn(async move |this, cx| {
            let (changed, link) = work.await;
            let refused = match &changed {
                Err(LinkError::Server(ServerError::PlanLimit(block))) => Some(*block),
                _ => None,
            };
            this.update(cx, |this, cx| {
                this.refused = refused;
                match link {
                    Ok(link) => this.follow_link(link, cx),
                    Err(error) => {
                        this.stop();
                        this.run = Run::Stopped(StartProblem::of(error));
                        AppStore::set_full_access(this.vault.location(), false, cx);
                        cx.notify();
                    }
                }
            })
            .ok();
            changed.map_err(|error| sentence(&error))
        })
    }

    fn follow_link(&mut self, link: Link, cx: &mut Context<Self>) {
        let is_same_vault = self
            .link
            .as_ref()
            .is_some_and(|known| (&known.vault, &known.server) == (&link.vault, &link.server));
        if self.link.is_some() && !is_same_vault {
            AppStore::set_full_access(self.vault.location(), false, cx);
        }
        self.link = Some(link);
        self.settle_account(cx);
        if !is_same_vault {
            self.overview = None;
            let linked = self.link.as_ref().and_then(|link| link.vault.as_ref());
            self.known_access =
                linked.and_then(|vault| known_access(self.vault.location(), vault, cx));
        }
        self.follow_access(cx);
        if !self.is_on() || !is_same_vault {
            self.stop();
        }
        if self.is_on() && !matches!(self.run, Run::On { .. }) {
            self.stop();
            self.start(cx);
        }
        self.keep_full_access(cx);
        cx.notify();
    }

    /// Finds the account that the folder belongs to. It is another one after someone else signed in
    /// where its person was. Returns whether it changed.
    fn settle_account(&mut self, cx: &mut Context<Self>) -> bool {
        let link = self.link.as_ref();
        let person = link.and_then(|link| link.person.clone());
        let is_linked = link.is_some_and(|link| link.vault.is_some());
        let server = self.server(cx);
        let first = server.as_ref().map(|server| SyncAccount::on(server, cx));
        let account = server.as_ref().map(|server| {
            let chosen = self.chosen_account.clone();
            let chosen = chosen.filter(|chosen| {
                let chosen = chosen.read(cx);
                chosen.signed_in().is_some() && chosen.server() == server
            });
            match (is_linked, chosen) {
                (true, _) => SyncAccount::of_person(server, person.as_ref(), cx),
                (false, Some(chosen)) => chosen,
                (false, None) => SyncAccount::any_on(server, cx),
            }
        });
        if account == self.account && !self.follow_account.is_empty() {
            return false;
        }
        let followed = [
            account.clone(),
            first.filter(|first| Some(first) != account.as_ref()),
        ];
        self.follow_account = followed
            .iter()
            .flatten()
            .map(|account| cx.observe(account, |this, _, cx| this.follow_account(cx)))
            .collect();
        self.account = account;
        true
    }

    /// The account that a folder without a vault gets one in.
    pub(crate) fn choose_account(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        self.chosen_account = Some(account.clone());
        self.settle_account(cx);
        cx.notify();
    }

    /// The first account of the server when only that one can tell whose folder this is.
    fn first_account(&self, cx: &mut Context<Self>) -> Option<Entity<SyncAccount>> {
        self.link.as_ref()?.person.as_ref()?;
        Some(SyncAccount::on(&self.server(cx)?, cx))
    }

    fn follow_account(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let has_changed = self.settle_account(cx);
        if self.waits_for_accounts
            && let Some(first) = self.first_account(cx)
        {
            let first = first.read(cx);
            match first.state() {
                _ if first.is_busy() => return,
                AccountState::Unknown => return,
                AccountState::Failed(problem) => {
                    self.waits_for_accounts = false;
                    self.run = Run::Stopped(StartProblem::Keychain(problem.clone()));
                    return;
                }
                AccountState::SignedOut | AccountState::SignedIn(_) => {}
            }
        }
        if has_changed || self.waits_for_accounts {
            self.stop();
            if self.is_on() {
                self.start(cx);
            }
            return;
        }
        let Some(account) = self.account.clone() else {
            return;
        };
        // A problem of one account says nothing about the next one.
        let is_active = !matches!(self.run, Run::Off);
        if is_active && *account.read(cx).state() == AccountState::SignedOut {
            let problem = self.signed_out(cx);
            self.leave(cx);
            self.run = Run::Stopped(problem);
            return;
        }
        let account = account.read(cx);
        let Some(has_keys) = account.signed_in().map(Account::has_keys) else {
            return;
        };
        if account.is_busy() {
            return;
        }
        let is_signed_out = match &self.run {
            Run::Stopped(problem) => matches!(
                problem,
                StartProblem::SignedOut | StartProblem::AccountDeleted
            ),
            Run::On { .. } => matches!(
                &self.status.phase,
                Phase::Interrupted {
                    problem: Problem::SignedOut,
                    ..
                }
            ),
            Run::Off | Run::Starting { .. } => false,
        };
        let waits_for_account = is_signed_out || has_keys && self.needs_password();
        if waits_for_account {
            self.sync_now(cx);
        }
    }

    fn signed_out(&self, cx: &mut Context<Self>) -> StartProblem {
        let person = self.link.as_ref().and_then(|link| link.person.as_ref());
        // An account that has nobody signed in belongs to no person, so the first one is asked too.
        let accounts = [self.account.clone(), self.first_account(cx)];
        let is_deleted = accounts.into_iter().flatten().any(|account| {
            let deleted = account.read(cx).deleted();
            deleted.is_some_and(|deleted| person.is_none_or(|person| person == deleted))
        });
        match is_deleted {
            true => StartProblem::AccountDeleted,
            false => StartProblem::SignedOut,
        }
    }

    /// Stops because the person does not want or may not have sync now, so the texts that it keeps
    /// for merges go too.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.stop();
        let (vault, ending) = (self.vault.clone(), self.ending.clone());
        cx.background_spawn(async move {
            if let Some(ending) = ending {
                while ending.recv().await.is_ok() {}
            }
            link::forget_starts(&vault);
        })
        .detach();
    }

    fn stop(&mut self) {
        self.task = Task::ready(());
        self.waits_for_accounts = false;
        if let Run::On { sync, .. } = mem::replace(&mut self.run, Run::Off) {
            self.ending = Some(sync.changes());
        }
        self.status = Status::default();
        self.told_lost = 0;
        self.tell_lost = Task::ready(());
        self.told_trades = Told::default();
        self.conflicts.clear();
        self.details = Details::Known;
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            self.run = Run::Stopped(StartProblem::NoOfficialServer);
            return;
        };
        let Some(link) = self.link.as_ref() else {
            return;
        };
        let link = link.clone();
        if let Some(first) = self.first_account(cx)
            && matches!(
                first.read(cx).state(),
                AccountState::Unknown | AccountState::Failed(_)
            )
        {
            first.update(cx, |first, cx| {
                if !first.is_busy() {
                    first.reload(cx);
                }
            });
            self.waits_for_accounts = true;
            self.run = Run::Starting {
                events: Vec::new(),
                problem: None,
            };
            return;
        }
        let account = account.read(cx);
        let (client, server) = (account.client().clone(), account.server().clone());
        self.run = Run::Starting {
            events: Vec::new(),
            problem: None,
        };
        let ending = self.ending.clone();
        let other = link
            .vault
            .clone()
            .map(|vault| other_that_syncs(self.vault.location(), (server.clone(), vault), cx));
        self.task = cx.spawn(async move |this, cx| {
            if let Some(ending) = ending {
                while ending.recv().await.is_ok() {}
            }
            if let Some(other) = other
                && let Some(other) = other.await
            {
                this.update(cx, |this, cx| this.give_way(other, cx)).ok();
                return;
            }
            let mut wait = FIRST_RETRY;
            loop {
                let prepared = this.update(cx, |this, _| {
                    this.ending = None;
                    if let Run::Starting { events, .. } = &mut this.run {
                        events.clear();
                    }
                    (this.vault.for_sync().downgrade(), this.unsaved.clone())
                });
                let Ok((vault, unsaved)) = prepared else {
                    return;
                };
                let (client, server) = (client.clone(), server.clone());
                let link = link.clone();
                let engine = cx.background_spawn(async move {
                    let files = link::open(&link, &client, &server)?;
                    Ok::<_, Failed>(Engine::open(EngineOptions {
                        vault: vault.upgrade().map_err(EngineError::from)?,
                        files,
                        preferences: link.preferences,
                        notes: Box::new(unsaved),
                        uploads_at_once: UPLOADS_AT_ONCE,
                    })?)
                });
                let failed = match engine.await {
                    Ok(engine) => {
                        this.update(cx, |this, cx| this.follow_engine(engine, cx))
                            .ok();
                        return;
                    }
                    Err(failed) => failed,
                };
                let updated = this.update(cx, |this, cx| {
                    this.did_not_start(&failed, cx);
                });
                let Some(pause) = failed.pause(wait).filter(|_| updated.is_ok()) else {
                    return;
                };
                cx.background_executor().timer(pause).await;
                wait = (wait * 2).min(LONGEST_RETRY);
            }
        });
    }

    fn start_later(&mut self, problem: StartProblem, cx: &mut Context<Self>) {
        self.run = Run::Starting {
            events: Vec::new(),
            problem: Some(problem),
        };
        self.task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LONGEST_RETRY).await;
            this.update(cx, Self::start).ok();
        });
    }

    fn did_not_start(&mut self, failed: &Failed, cx: &mut Context<Self>) {
        log::warn!("sync does not start: {:?}", failed.problem);
        match &mut self.run {
            Run::Starting { problem, .. } if failed.pause(FIRST_RETRY).is_some() => {
                *problem = Some(failed.problem.clone());
            }
            run => {
                *run = Run::Stopped(failed.problem.clone());
                if failed.problem == StartProblem::SignedOut {
                    self.run = Run::Stopped(self.signed_out(cx));
                }
            }
        }
        self.keep_full_access(cx);
        if matches!(
            failed.problem,
            StartProblem::SignedOut | StartProblem::KeysLocked
        ) && let Some(account) = &self.account
        {
            account.update(cx, |account, cx| account.load(cx));
        }
        cx.notify();
    }

    fn follow_engine(&mut self, engine: Engine, cx: &mut Context<Self>) {
        let vault = self.link.as_ref().and_then(|link| link.vault.clone());
        if let Some((account, vault)) = self.account.clone().zip(vault) {
            cx.defer(move |cx| {
                AccountLists::of(cx).update(cx, |lists, cx| lists.learn(&account, &vault, cx));
            });
        }
        let sync = match Sync::start(engine) {
            Ok(sync) => sync,
            Err(error) => {
                self.start_later(StartProblem::Other(sentence(&error)), cx);
                cx.notify();
                return;
            }
        };
        let changes = sync.changes();
        let follow = cx.spawn(async move |this, cx| {
            while changes.recv().await.is_ok() {
                if this.update(cx, Self::read_status).is_err() {
                    return;
                }
            }
            this.update(cx, Self::engine_failed).ok();
        });
        let run = Run::On {
            sync,
            _follow: follow,
        };
        if let (Run::Starting { events, .. }, Run::On { sync, .. }) =
            (mem::replace(&mut self.run, run), &self.run)
        {
            for event in events {
                sync.vault_changed(event);
            }
        }
        self.read_status(cx);
        self.read_sharing(cx);
    }

    /// Only a panic ends an engine that nobody stopped.
    fn engine_failed(&mut self, cx: &mut Context<Self>) {
        self.stop();
        self.failures.retain(|failure| failure.elapsed() < AN_HOUR);
        self.failures.push(Instant::now());
        let has_hope = self.failures.len() <= RESTARTS_IN_AN_HOUR;
        log::error!("the sync engine failed, and starts again: {has_hope}");
        if has_hope {
            self.start(cx);
        } else {
            self.run = Run::Stopped(StartProblem::KeepsFailing);
        }
        cx.notify();
    }

    /// Asks the server again who shares the vault, because it does not tell every change.
    pub fn refresh_sharing(&self, cx: &mut Context<Self>) {
        if self.is_running() {
            self.read_sharing(cx);
        }
    }

    fn read_sharing(&self, cx: &mut Context<Self>) {
        let id = self.link.as_ref().and_then(|link| link.vault.clone());
        let Some((id, account)) = id.zip(self.account.as_ref()) else {
            return;
        };
        account.update(cx, |account, cx| account.load(cx));
        let client = account.read(cx).client().clone();
        let asked = id.clone();
        let overview = cx.background_spawn(async move { client.overview(&asked) });
        cx.spawn(async move |this, cx| {
            let overview = match overview.await {
                Ok(overview) => overview,
                Err(error) => {
                    log::warn!("cannot tell who shares the vault: {error}");
                    return;
                }
            };
            this.update(cx, |this, cx| {
                this.take_overview(&id, overview, cx);
            })
            .ok();
        })
        .detach();
    }

    fn take_overview(&mut self, vault: &VaultId, overview: VaultOverview, cx: &mut Context<Self>) {
        let linked = self.link.as_ref().and_then(|link| link.vault.as_ref());
        if linked == Some(vault) {
            self.overview = Some(Arc::new(overview));
            self.follow_access(cx);
            self.keep_full_access(cx);
            cx.notify();
        }
    }

    fn read_status(&mut self, cx: &mut Context<Self>) {
        let Run::On { sync, .. } = &self.run else {
            return;
        };
        let was_signed_out = self.is_signed_out();
        self.status = sync.status();
        self.tell_lost(cx);
        if self.status.phase != Phase::Syncing {
            let (closed, held) = (&self.status.closed, &self.status.held);
            for trade in self.told_trades.take(closed, held) {
                cx.emit(trade);
            }
        }
        let is_new = match (&self.status.overview, &self.engine_overview) {
            (Some(overview), Some(known)) => !Arc::ptr_eq(overview, known),
            (overview, _) => overview.is_some(),
        };
        if is_new {
            self.engine_overview.clone_from(&self.status.overview);
            self.overview.clone_from(&self.status.overview);
            self.follow_access(cx);
        }
        self.keep_full_access(cx);
        if self.is_signed_out()
            && !was_signed_out
            && let Some(account) = &self.account
        {
            account.update(cx, SyncAccount::reload);
        }
        self.ask_for_details(cx);
        cx.notify();
    }

    /// Tells it once for all files, when sync has gone through them. A note that is open goes a
    /// moment after the others, when its text is saved.
    fn tell_lost(&mut self, cx: &mut Context<Self>) {
        if self.status.lost == self.told_lost || self.status.phase == Phase::Syncing {
            return;
        }
        self.tell_lost = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOST_NOTICE_DELAY).await;
            this.update(cx, |this, cx| {
                let new = this.status.lost.saturating_sub(this.told_lost);
                if new > 0 && this.status.phase != Phase::Syncing {
                    this.told_lost = this.status.lost;
                    cx.emit(Lost(new));
                }
            })
            .ok();
        });
    }

    fn is_signed_out(&self) -> bool {
        matches!(
            &self.status.phase,
            Phase::Interrupted {
                problem: Problem::SignedOut,
                ..
            }
        )
    }

    /// The engine answers between two files, so this never waits for it.
    fn ask_for_details(&mut self, cx: &mut Context<Self>) {
        let Run::On { sync, .. } = &self.run else {
            return;
        };
        if self.details != Details::Known {
            self.details = Details::AskedAndOutdated;
            return;
        }
        self.details = Details::Asked;
        let details = sync.run(|engine| (engine.conflicts(), engine.activities(LOG_LINES_READ)));
        cx.spawn(async move |this, cx| {
            let Ok((conflicts, activities)) = details.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                if !matches!(this.run, Run::On { .. }) {
                    return;
                }
                this.conflicts = conflicts;
                match activities {
                    Ok(activities) => this.follow_activities(activities, cx),
                    Err(error) => log::error!("could not read the sync log: {error}"),
                }
                let is_outdated = this.details == Details::AskedAndOutdated;
                this.details = Details::Known;
                if is_outdated {
                    this.ask_for_details(cx);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Tells the person when sync undid what they wrote. Their settings follow the vault silently.
    fn follow_activities(&mut self, mut activities: Vec<Activity>, cx: &mut Context<Self>) {
        let new = activities
            .iter()
            .filter(|activity| activity.at > self.told_until);
        let undone: Vec<_> = new
            .filter(|activity| activity.kind == ActivityKind::Restored)
            .filter_map(|activity| VaultPath::parse(&activity.path).ok())
            .filter(|path| !path.as_str().starts_with(".pitaya/"))
            .collect();
        if let Some(latest) = activities.first() {
            self.told_until = self.told_until.max(latest.at);
        }
        if !undone.is_empty() {
            cx.emit(Undone(undone));
        }
        activities.truncate(LOG_LINES);
        self.activities = activities;
    }

    fn follow_vault(&mut self, event: &VaultEvent) {
        match &mut self.run {
            Run::On { sync, .. } => sync.vault_changed(event.clone()),
            Run::Starting { events, .. } => events.push(event.clone()),
            Run::Off | Run::Stopped(_) => {}
        }
    }

    async fn save_open(
        this: &WeakEntity<Self>,
        note: &VaultPath,
        cx: &mut AsyncApp,
    ) -> anyhow::Result<()> {
        let open = this.read_with(cx, |this, _| this.open.clone())?;
        let document = open.read_with(cx, |open, cx| {
            let mut unsaved = open.unsaved_documents(cx);
            unsaved
                .find(|document| document.read(cx).path() == note)
                .cloned()
        })?;
        if let Some(document) = document {
            document.update(cx, |document, cx| document.flush(cx)).await;
        }
        this.update(cx, |this, cx| {
            if let Some(open) = open.upgrade() {
                this.follow_unsaved(open, cx);
            }
        })
    }

    fn follow_unsaved(&mut self, open: Entity<OpenVault>, cx: &mut Context<Self>) {
        let unsaved = open.read(cx).unsaved_documents(cx);
        let unsaved = unsaved
            .map(|document| document.read(cx).path().clone())
            .collect();
        let before = mem::replace(&mut *self.unsaved.notes.lock(), unsaved);
        let has_waited = self.status.waiting.iter().any(|file| {
            let mut notes = before.iter();
            notes.any(|note| note.as_str() == file.path && !self.unsaved.has_unsaved(note))
        });
        if has_waited {
            self.sync_now(cx);
        }
    }
}

fn clock_time(at: SystemTime) -> String {
    Zoned::try_from(at).map_or_else(|_| String::new(), |at| at.strftime("%H:%M").to_string())
}

pub(crate) fn problem_summary(problem: &Problem) -> Summary {
    let text = match problem {
        Problem::Offline => return StartProblem::Offline.summary(),
        Problem::Untrusted(reason) => {
            return StartProblem::Untrusted(reason.into()).summary();
        }
        Problem::SignedOut => return StartProblem::SignedOut.summary(),
        Problem::Plan(block) => return StartProblem::Plan(*block).summary(),
        Problem::KeysLocked => return StartProblem::KeysLocked.summary(),
        Problem::NoAccess => return StartProblem::NoAccess.summary(),
        Problem::ServerTooOld => tr!("The server is too old for this app"),
        Problem::AppTooOld => {
            return Summary {
                detail: Some(
                    tr!(
                        "The server needs a newer version. Update Pitaya to sync again. Your \
                         notes are safe on this computer."
                    )
                    .into(),
                ),
                ..Summary::new(
                    tr!("Pitaya is too old for the server"),
                    IconName::CircleWarning,
                )
            };
        }
        Problem::WrongKey => tr!("The key does not open this vault"),
        Problem::VaultLost => tr!("The vault folder is gone"),
        Problem::Server(_) => tr!("The server has a problem"),
        Problem::Busy => tr!("The server asks to wait"),
        Problem::Device(_) => tr!("Sync cannot keep its state"),
    };
    let detail = match problem {
        Problem::Server(detail) | Problem::Device(detail) => Some(sentence(detail)),
        _ => None,
    };
    Summary {
        detail,
        ..Summary::new(text, IconName::CircleWarning)
    }
}
