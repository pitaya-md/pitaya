//! Keeps an open vault in sync, with the engine of the desktop. The app hears of it through a
//! [`SyncListener`], and `index.ts` of the Expo module `pitaya-core` describes what it hears.

use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use async_channel::Receiver;
use parking_lot::{Condvar, Mutex};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Serialize, Serializer};
use sync::{Access, AccessRule, SyncPath, SyncPreferences, SyncRules, VaultId, wire};
use sync_client::{Client, Error as ServerError, VaultFiles};
use sync_engine::{
    Activity, ActivityKind, Engine, EngineOptions, OpenNotes, Phase, Resolution, ServerHistory,
    Status, Sync, link, link::Link, link::LinkError, moved_entries,
};
use vault::{Change, Revision, VaultEvent, VaultPath, WeakVault};

use crate::{
    CoreError, OpenVault, Problem, Server, VaultEntry,
    error::json,
    known_access::KnownAccess,
    old_sync_state,
    open_vault::{milliseconds, parse},
};

const UPLOADS_AT_ONCE: usize = 4;
const FIRST_RETRY: Duration = Duration::from_secs(2);
const LONGEST_RETRY: Duration = Duration::from_secs(60);
/// Without access to the vault, trying often helps nobody.
const ACCESS_RETRY: Duration = Duration::from_secs(10 * 60);
/// How long the engine waits for the app to save an open note.
const LONGEST_SAVE: Duration = Duration::from_secs(2);
/// A message can be on its way for this long. One that comes later was sent after the text arrived.
const ON_THE_WAY: Duration = Duration::from_secs(5);
/// After that, another device can lead because the connection of this phone ended. It is longer than
/// the engine waits to ask again.
const PROOF_COUNTS: Duration = Duration::from_secs(10);
const LOG_LINES: usize = 200;

/// Hears what sync does, as JSON, from any thread and in order.
#[uniffi::export(with_foreign)]
pub trait SyncListener: Send + std::marker::Sync {
    fn tell(&self, event: String);
}

/// What this phone does with a note that others edit at the same time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum LiveRole {
    /// It sends the text of everyone.
    Leader,
    /// Another device sends it.
    Follower,
}

impl From<LiveRole> for sync_engine::LiveRole {
    fn from(role: LiveRole) -> Self {
        match role {
            LiveRole::Leader => Self::Leader,
            LiveRole::Follower => Self::Follower,
        }
    }
}

/// Which text a note with a conflict keeps.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum KeptSide {
    Local,
    Remote,
    /// The text that the person made of both.
    Text {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ConflictTexts {
    pub local: String,
    pub remote: String,
}

/// A version of a file on the server.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SyncedVersion {
    pub version: u32,
    pub author_name: Option<String>,
    pub is_author_deleted: bool,
    pub device_id: Option<String>,
    pub device_name: Option<String>,
    /// As the server writes a time, in RFC 3339.
    pub created_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct DeletedFile {
    pub path: String,
    pub version: u32,
    pub deleted_at: Option<String>,
}

/// Who made a file and who changed it last, by their ids on the server.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, uniffi::Record)]
#[serde(rename_all = "camelCase")]
pub struct FileOrigin {
    pub created_at: Option<String>,
    pub created_by: Option<String>,
    pub edited_at: Option<String>,
    pub edited_by: Option<String>,
    pub device_id: Option<String>,
}

#[derive(Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Event<'a> {
    Status(StatusLine),
    Details {
        conflicts: Vec<String>,
        /// What sync did since the last event of this kind, the oldest first.
        activities: Vec<ActivityLine>,
    },
    Files {
        changes: Vec<FileChange>,
    },
    /// The app has to save the note now, because sync waits for it.
    Save {
        note: &'a str,
    },
    /// A rename changed what is excluded.
    Preferences {
        preferences: &'a SyncPreferences,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusLine {
    phase: &'static str,
    problem: Option<ProblemLine>,
    pending: usize,
    done: usize,
    is_full: bool,
    waiting: Vec<WaitingLine>,
    last_synced: Option<f64>,
    access: Option<AccessLine>,
}

#[derive(Serialize)]
struct ProblemLine {
    kind: &'static str,
    reason: String,
}

#[derive(Serialize)]
struct WaitingLine {
    path: String,
    reason: String,
}

#[derive(Serialize)]
struct AccessLine {
    all: bool,
    base: &'static str,
    rules: Vec<AccessRule>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ActivityLine {
    at: f64,
    #[serde(serialize_with = "in_script")]
    kind: ActivityKind,
    path: String,
    is_problem: bool,
    text: String,
}

#[derive(Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum FileChange {
    Created {
        path: String,
    },
    Modified {
        path: String,
        entry: Option<VaultEntry>,
    },
    Deleted {
        path: String,
    },
    Renamed {
        from: String,
        path: String,
    },
}

/// Nothing here holds a lock while it calls the app or waits for the engine.
#[derive(Default)]
pub(crate) struct SyncState {
    run: Mutex<Run>,
    notes: Arc<Notes>,
    /// The notes that are edited together with others, also before the engine runs.
    live: Mutex<FxHashMap<SyncPath, LiveRole>>,
    /// Locked after `run`, never before.
    access: Mutex<KnownAccess>,
}

#[derive(Default)]
struct Run {
    active: Option<Active>,
    /// Ends once the last engine has. Another one may only start then.
    worker: Option<JoinHandle<()>>,
}

struct Active {
    stage: Stage,
    listener: Arc<dyn SyncListener>,
    preferences: SyncPreferences,
    is_paused: bool,
    /// Has the worker try again at once. The worker ends when it is dropped.
    again: mpsc::Sender<()>,
}

enum Stage {
    /// The engine gets what happens until it runs.
    Starting(Vec<VaultEvent>),
    Running(Sync),
}

/// The notes with text that is not on the disk yet, which the engine must not write to.
#[derive(Default)]
struct Notes {
    unsaved: Mutex<FxHashSet<VaultPath>>,
    changed: Condvar,
    reached: Mutex<FxHashMap<VaultPath, Reached>>,
}

/// Whether the others have what is in the file of a live note. The app sends the text to them before
/// it saves it, but it cannot ask the server for an answer. So a sign of life counts that came in
/// well after the text was in the file. A dead connection gives none.
#[derive(Default)]
struct Reached {
    asked: Option<(Revision, Instant)>,
    heard: Option<Instant>,
}

impl Reached {
    fn is_known(&mut self, file: Revision, now: Instant) -> bool {
        match self.asked {
            Some((asked, at)) if asked == file => self.heard.is_some_and(|heard| {
                heard >= at + ON_THE_WAY && now.saturating_duration_since(heard) < PROOF_COUNTS
            }),
            _ => {
                self.asked = Some((file, now));
                false
            }
        }
    }
}

struct AskedNotes {
    notes: Arc<Notes>,
    listener: Arc<dyn SyncListener>,
}

impl OpenNotes for AskedNotes {
    fn has_unsaved(&self, note: &VaultPath) -> bool {
        self.notes.unsaved.lock().contains(note)
    }

    fn save(&self, note: &VaultPath) {
        tell(
            &*self.listener,
            &Event::Save {
                note: note.as_str(),
            },
        );
        let deadline = Instant::now() + LONGEST_SAVE;
        let mut unsaved = self.notes.unsaved.lock();
        while unsaved.contains(note) {
            if self
                .notes
                .changed
                .wait_until(&mut unsaved, deadline)
                .timed_out()
            {
                log::debug!("an open note was not saved for sync in time");
                return;
            }
        }
    }

    fn has_reached_others(&self, note: &VaultPath, file: Revision) -> bool {
        let mut reached = self.notes.reached.lock();
        let reached = reached.entry(note.clone()).or_default();
        reached.is_known(file, Instant::now())
    }
}

/// What the worker needs to start an engine.
struct Start {
    vault: WeakVault,
    client: Client,
    id: VaultId,
    old_state: Option<PathBuf>,
}

struct Failed {
    problem: ProblemLine,
    retry: Retry,
}

enum Retry {
    Soon,
    Rarely,
    /// Only the person can help.
    WhenAsked,
}

impl Failed {
    fn device(error: &dyn std::error::Error) -> Self {
        Self {
            problem: ProblemLine::new("device", error),
            retry: Retry::WhenAsked,
        }
    }
}

impl From<LinkError> for Failed {
    fn from(error: LinkError) -> Self {
        let (kind, retry) = match &error {
            LinkError::Server(error) => return error.into(),
            LinkError::WaitingForKey => ("waitingForKey", Retry::Soon),
            LinkError::KeyLost => ("keyLost", Retry::WhenAsked),
            _ => ("device", Retry::WhenAsked),
        };
        Self {
            problem: ProblemLine::new(kind, &error),
            retry,
        }
    }
}

impl From<&ServerError> for Failed {
    fn from(error: &ServerError) -> Self {
        let kind = match error {
            ServerError::Offline(_) => "offline",
            ServerError::Busy { .. } => "busy",
            ServerError::SignedOut => "signedOut",
            ServerError::KeysLocked => "keysLocked",
            ServerError::NoAccess(_) => "noAccess",
            ServerError::PlanLimit(block) => plan_problem(*block),
            ServerError::ServerTooOld => "serverTooOld",
            _ => "server",
        };
        Self {
            problem: ProblemLine::new(kind, error),
            retry: match error {
                ServerError::NoAccess(_) | ServerError::PlanLimit(_) => Retry::Rarely,
                error if error.is_temporary() => Retry::Soon,
                _ => Retry::WhenAsked,
            },
        }
    }
}

impl From<old_sync_state::Error> for Failed {
    fn from(error: old_sync_state::Error) -> Self {
        match &error {
            old_sync_state::Error::Server(error) => error.into(),
            error => Self::device(error),
        }
    }
}

impl From<sync_engine::Error> for Failed {
    fn from(error: sync_engine::Error) -> Self {
        Self::device(&error)
    }
}

impl From<vault::Error> for Failed {
    fn from(error: vault::Error) -> Self {
        Self::device(&error)
    }
}

impl ProblemLine {
    fn new(kind: &'static str, error: &dyn std::error::Error) -> Self {
        Self {
            kind,
            reason: error.to_string(),
        }
    }
}

fn plan_problem(block: wire::SubscriptionBlock) -> &'static str {
    match block {
        wire::SubscriptionBlock::Required => "planRequired",
        wire::SubscriptionBlock::Expired => "planExpired",
    }
}

impl From<&sync_engine::Problem> for ProblemLine {
    fn from(problem: &sync_engine::Problem) -> Self {
        use sync_engine::Problem;
        let (kind, reason) = match problem {
            Problem::Offline => ("offline", "The server does not answer."),
            Problem::Server(reason) => ("server", reason.as_str()),
            Problem::Busy => ("busy", "The server asks to wait."),
            Problem::SignedOut => ("signedOut", "Nobody is signed in."),
            Problem::KeysLocked => ("keysLocked", "The keys of the account are locked."),
            Problem::NoAccess => ("noAccess", "You no longer have access to this vault."),
            Problem::Plan(block) => (plan_problem(*block), "The plan does not include sync."),
            Problem::ServerTooOld => ("serverTooOld", "The server is too old for this app."),
            Problem::WrongKey => ("wrongKey", "The key does not open this vault."),
            Problem::VaultLost => ("vaultLost", "The folder of the vault is gone."),
            Problem::Device(reason) => ("device", reason.as_str()),
        };
        Self {
            kind,
            reason: reason.to_owned(),
        }
    }
}

impl StatusLine {
    fn starting(problem: Option<ProblemLine>) -> Self {
        Self::of(
            &Status {
                phase: Phase::Starting,
                ..Status::default()
            },
            problem,
        )
    }

    fn of(status: &Status, problem: Option<ProblemLine>) -> Self {
        let (phase, problem) = match &status.phase {
            Phase::Starting if problem.is_some() => ("interrupted", problem),
            Phase::Starting => ("starting", None),
            Phase::Syncing => ("syncing", None),
            Phase::UpToDate => ("upToDate", None),
            Phase::Paused => ("paused", None),
            Phase::Interrupted { problem, .. } => ("interrupted", Some(problem.into())),
        };
        let waiting = status.waiting.iter().map(|file| WaitingLine {
            path: file.path.clone(),
            reason: file.reason.clone(),
        });
        let overview = status.overview.as_ref();
        Self {
            phase,
            problem,
            pending: status.pending,
            done: status.done,
            is_full: status.is_full,
            waiting: waiting.collect(),
            last_synced: status.last_synced.map(milliseconds),
            access: overview.map(|overview| AccessLine::from(&overview.access)),
        }
    }
}

impl From<&Access> for AccessLine {
    fn from(access: &Access) -> Self {
        match access {
            Access::Full => Self {
                all: true,
                base: "edit",
                rules: Vec::new(),
            },
            Access::Limited { base, rules } => Self {
                all: false,
                base: match base {
                    sync::AccessLevel::None => "none",
                    sync::AccessLevel::View => "view",
                    sync::AccessLevel::Edit => "edit",
                },
                rules: rules.clone(),
            },
        }
    }
}

impl From<&Activity> for ActivityLine {
    fn from(activity: &Activity) -> Self {
        Self {
            at: milliseconds(activity.at),
            kind: activity.kind,
            path: activity.path.clone(),
            is_problem: activity.kind.is_problem(),
            text: activity.to_string(),
        }
    }
}

/// `DeletedThere` as `deletedThere`.
fn in_script<S: Serializer>(kind: &ActivityKind, serializer: S) -> Result<S::Ok, S::Error> {
    let mut name = format!("{kind:?}");
    name[..1].make_ascii_lowercase();
    serializer.serialize_str(&name)
}

fn tell(listener: &dyn SyncListener, event: &Event<'_>) {
    match serde_json::to_string(event) {
        Ok(event) => listener.tell(event),
        Err(error) => log::error!("an event of sync has no text: {error}"),
    }
}

/// Hands every event of the vault to the engine, in order, and to the app while sync is on.
pub(crate) fn follow_vault(
    events: Receiver<VaultEvent>,
    state: &Arc<SyncState>,
) -> Result<(), CoreError> {
    let state = Arc::clone(state);
    spawn("vault events", move || {
        while let Ok(event) = events.recv_blocking() {
            state.vault_changed(&event);
        }
    })
    .map(drop)
}

fn spawn(name: &str, work: impl FnOnce() + Send + 'static) -> Result<JoinHandle<()>, CoreError> {
    let thread = thread::Builder::new().name(name.to_owned()).spawn(work);
    thread.map_err(|error: io::Error| CoreError::Failed {
        problem: Problem::Other,
        reason: error.to_string(),
    })
}

fn changes_in(event: &VaultEvent) -> Vec<FileChange> {
    let path = |path: &VaultPath| path.as_str().to_owned();
    match event {
        VaultEvent::Changed { changes, .. } => changes
            .iter()
            .map(|change| match change {
                Change::Added(entry) => FileChange::Created {
                    path: path(entry.path()),
                },
                Change::Modified { entry, .. } => FileChange::Modified {
                    path: path(entry.path()),
                    entry: Some(VaultEntry::from(entry)),
                },
                Change::Removed(entry) => FileChange::Deleted {
                    path: path(entry.path()),
                },
                Change::Renamed { from, to } => FileChange::Renamed {
                    from: path(from),
                    path: path(to),
                },
            })
            .collect(),
        VaultEvent::ConfigChanged(paths) => paths
            .iter()
            .map(|changed| FileChange::Modified {
                path: path(changed),
                entry: None,
            })
            .collect(),
        VaultEvent::Replaced { .. } | VaultEvent::Skipped(_) | VaultEvent::RootLost => Vec::new(),
    }
}

/// Changes what is excluded when a rename gives it another name. The engine does the same.
fn follow_renames(preferences: &mut SyncPreferences, event: &VaultEvent) -> bool {
    let VaultEvent::Changed {
        changes, snapshot, ..
    } = event
    else {
        return false;
    };
    let mut has_changed = false;
    for change in changes {
        if let Change::Renamed { from, to } = change {
            let moved = moved_entries(snapshot, to);
            let moved = moved
                .iter()
                .map(|(rest, is_folder)| (rest.as_str(), *is_folder));
            has_changed |= preferences.follow_move(from.as_str(), to.as_str(), moved);
        }
    }
    has_changed
}

impl SyncState {
    fn vault_changed(&self, event: &VaultEvent) {
        let mut run = self.run.lock();
        let Some(active) = &mut run.active else {
            return;
        };
        match &mut active.stage {
            Stage::Starting(events) => events.push(event.clone()),
            Stage::Running(sync) => sync.vault_changed(event.clone()),
        }
        let preferences =
            follow_renames(&mut active.preferences, event).then(|| active.preferences.clone());
        let listener = Arc::clone(&active.listener);
        drop(run);
        if let Some(preferences) = &preferences {
            tell(&*listener, &Event::Preferences { preferences });
        }
        let changes = changes_in(event);
        if !changes.is_empty() {
            tell(&*listener, &Event::Files { changes });
        }
    }

    /// Ends what syncs now. What ends goes on for as long as one request.
    pub(crate) fn stop(&self) {
        drop(self.run.lock().active.take());
    }

    fn with_sync<T>(&self, ask: impl FnOnce(&Sync) -> T) -> Result<T, CoreError> {
        match &self.run.lock().active {
            Some(Active {
                stage: Stage::Running(sync),
                ..
            }) => Ok(ask(sync)),
            _ => Err(CoreError::Failed {
                problem: Problem::Offline,
                reason: "sync is not connected to the server".to_owned(),
            }),
        }
    }

    fn history(&self) -> Result<ServerHistory, CoreError> {
        self.with_sync(|sync| sync.history().clone())
    }

    /// Runs until the engine ended, or until nobody wants one any more.
    fn work(&self, start: &Start, listener: &Arc<dyn SyncListener>, again: &mpsc::Receiver<()>) {
        let Some(engine) = self.open_engine(start, listener, again) else {
            return;
        };
        let last = engine.activities(1).ok().and_then(|mut last| last.pop());
        let last = Arc::new(Mutex::new(last));
        let sync = match Sync::start(engine) {
            Ok(sync) => sync,
            Err(error) => {
                let problem = ProblemLine::new("device", &error);
                tell(
                    &**listener,
                    &Event::Status(StatusLine::starting(Some(problem))),
                );
                return;
            }
        };
        let changes = sync.changes();
        self.run_engine(sync, again);
        let is_asked = Arc::<Mutex<bool>>::default();
        loop {
            self.publish(start, listener);
            self.ask_for_details(listener, &last, &is_asked);
            if changes.recv_blocking().is_err() {
                return;
            }
        }
    }

    fn open_engine(
        &self,
        start: &Start,
        listener: &Arc<dyn SyncListener>,
        again: &mpsc::Receiver<()>,
    ) -> Option<Engine> {
        let mut wait = FIRST_RETRY;
        tell(&**listener, &Event::Status(StatusLine::starting(None)));
        loop {
            let (is_paused, preferences) = {
                let mut run = self.run.lock();
                if matches!(again.try_recv(), Err(TryRecvError::Disconnected)) {
                    return None;
                }
                let active = run.active.as_mut()?;
                if let Stage::Starting(events) = &mut active.stage {
                    events.clear();
                }
                (active.is_paused, active.preferences.clone())
            };
            if is_paused {
                again.recv().ok()?;
                continue;
            }
            let notes = AskedNotes {
                notes: Arc::clone(&self.notes),
                listener: Arc::clone(listener),
            };
            let failed = match start.open(preferences, notes) {
                Ok(engine) => return Some(engine),
                Err(failed) => failed,
            };
            log::warn!("sync does not start: {}", failed.problem.kind);
            let pause = match failed.retry {
                Retry::Soon => Some(wait),
                Retry::Rarely => Some(ACCESS_RETRY),
                Retry::WhenAsked => None,
            };
            let problem = Some(failed.problem);
            tell(&**listener, &Event::Status(StatusLine::starting(problem)));
            let answer = match pause {
                Some(pause) => again.recv_timeout(pause),
                None => again.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            wait = match answer {
                Ok(()) => FIRST_RETRY,
                Err(RecvTimeoutError::Timeout) => (wait * 2).min(LONGEST_RETRY),
                Err(RecvTimeoutError::Disconnected) => return None,
            };
        }
    }

    /// Drops the engine when sync was stopped meanwhile.
    fn run_engine(&self, sync: Sync, again: &mpsc::Receiver<()>) {
        let mut run = self.run.lock();
        if matches!(again.try_recv(), Err(TryRecvError::Disconnected)) {
            return;
        }
        let Some(active) = &mut run.active else {
            return;
        };
        if let Stage::Starting(events) = &mut active.stage {
            for event in events.drain(..) {
                sync.vault_changed(event);
            }
        }
        if active.is_paused {
            sync.pause();
        }
        for (note, role) in &*self.live.lock() {
            set_live(&sync, note.clone(), Some(*role));
        }
        active.stage = Stage::Running(sync);
    }

    fn publish(&self, start: &Start, listener: &Arc<dyn SyncListener>) {
        let run = self.run.lock();
        let Some(Active {
            stage: Stage::Running(sync),
            preferences,
            ..
        }) = &run.active
        else {
            return;
        };
        let status = sync.status();
        if let Some(overview) = &status.overview
            && let Ok(vault) = start.vault.upgrade()
        {
            let mut access = self.access.lock();
            access.hear(&vault, &start.id, &overview.access);
            access.apply(&vault, preferences);
        }
        drop(run);
        tell(&**listener, &Event::Status(StatusLine::of(&status, None)));
    }

    /// The engine answers between two files, and tells the app itself, so nobody waits for it.
    fn ask_for_details(
        &self,
        listener: &Arc<dyn SyncListener>,
        last: &Arc<Mutex<Option<Activity>>>,
        is_asked: &Arc<Mutex<bool>>,
    ) {
        if std::mem::replace(&mut *is_asked.lock(), true) {
            return;
        }
        let (listener, last, is_asked) =
            (Arc::clone(listener), Arc::clone(last), Arc::clone(is_asked));
        let asked = self.with_sync(|sync| {
            drop(sync.run(move |engine| {
                *is_asked.lock() = false;
                tell_details(engine, &*listener, &mut last.lock());
            }));
        });
        if asked.is_err() {
            log::trace!("sync ended before it told what it did");
        }
    }
}

impl Start {
    fn open(&self, preferences: SyncPreferences, notes: AskedNotes) -> Result<Engine, Failed> {
        let vault = self.vault.upgrade()?;
        let linked = link::read(&vault)?;
        let link = Link {
            person: linked
                .person
                .filter(|_| linked.vault.as_ref() == Some(&self.id)),
            vault: Some(self.id.clone()),
            server: link::Server::Official,
            is_enabled: true,
            preferences,
        };
        let files = link::open(&link, &self.client, self.client.server())?;
        if let Some(old) = &self.old_state {
            let rules = SyncRules::new(link.preferences.clone());
            old_sync_state::take(old, &vault, &files, &rules)?;
        }
        Ok(Engine::open(EngineOptions {
            vault,
            files,
            preferences: link.preferences,
            notes: Box::new(notes),
            uploads_at_once: UPLOADS_AT_ONCE,
        })?)
    }
}

fn tell_details(engine: &Engine, listener: &dyn SyncListener, last: &mut Option<Activity>) {
    let mut new = engine.activities(LOG_LINES).unwrap_or_else(|error| {
        log::error!("could not read the sync log: {error}");
        Vec::new()
    });
    let known = new
        .iter()
        .position(|activity| Some(activity) == last.as_ref());
    new.truncate(known.unwrap_or(new.len()));
    if let Some(latest) = new.first() {
        *last = Some(latest.clone());
    }
    let conflicts = engine.conflicts().into_iter();
    let details = Event::Details {
        conflicts: conflicts.map(|note| note.as_str().to_owned()).collect(),
        activities: new.iter().rev().map(ActivityLine::from).collect(),
    };
    tell(listener, &details);
}

fn set_live(sync: &Sync, note: SyncPath, role: Option<LiveRole>) {
    drop(sync.run(move |engine| {
        if let Err(error) = engine.set_live_role(&note, role.map(Into::into)) {
            log::error!("sync does not know who shares a note: {error}");
        }
    }));
}

fn failed(error: &dyn std::error::Error) -> CoreError {
    CoreError::Failed {
        problem: Problem::Other,
        reason: error.to_string(),
    }
}

fn synced_path(path: &str) -> Result<SyncPath, CoreError> {
    path.parse().map_err(|error| failed(&error))
}

/// A server that counts further than this has other problems.
fn version(number: u64) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

#[uniffi::export]
impl OpenVault {
    /// Has the vault refuse, before sync connects, what this person could not change when it last
    /// did. `state` is the file of the app that keeps this.
    pub fn follow_known_access(&self, state: &str) {
        let mut access = self.sync.access.lock();
        access.keep_in(state);
        match link::read(&self.vault) {
            Ok(Link {
                vault: Some(id),
                preferences,
                ..
            }) => {
                access.recall(&self.vault, &id);
                access.apply(&self.vault, &preferences);
            }
            Ok(_) => {}
            Err(error) => log::error!("what this person may change is not known: {error}"),
        }
    }

    /// What this person may change as JSON, or `None` before the server ever said it.
    pub fn known_access(&self) -> Result<Option<String>, CoreError> {
        let access = self.sync.access.lock();
        access
            .access()
            .map(|access| json(&AccessLine::from(access)))
            .transpose()
    }

    /// Syncs with a vault on the server until [`OpenVault::stop_sync`], and tries again by itself
    /// after a problem that can pass. `old_state` is where the app kept its sync state before.
    pub fn start_sync(
        &self,
        server: Arc<Server>,
        id: String,
        old_state: Option<String>,
        listener: Arc<dyn SyncListener>,
    ) -> Result<(), CoreError> {
        let preferences = link::read(&self.vault).map_err(|error| failed(&error))?;
        let preferences = preferences.preferences;
        let (again, asked) = mpsc::channel();
        let start = Start {
            vault: self.vault.for_sync().downgrade(),
            client: server.client.clone(),
            id: VaultId::new(id),
            old_state: old_state.map(PathBuf::from),
        };
        let state = Arc::clone(&self.sync);
        let mut run = self.sync.run.lock();
        let former = run.worker.take();
        let mut access = self.sync.access.lock();
        access.recall(&self.vault, &start.id);
        access.apply(&self.vault, &preferences);
        drop(access);
        run.active = Some(Active {
            stage: Stage::Starting(Vec::new()),
            listener: Arc::clone(&listener),
            preferences,
            is_paused: false,
            again,
        });
        run.worker = Some(spawn("sync start", move || {
            wait_for(former);
            state.work(&start, &listener, &asked);
        })?);
        Ok(())
    }

    /// `is_unlinked` says that the vault leaves the server, so what is kept for merges goes and
    /// everything can change again.
    pub fn stop_sync(&self, is_unlinked: bool) -> Result<(), CoreError> {
        self.sync.stop();
        if !is_unlinked {
            return Ok(());
        }
        self.sync.access.lock().forget(&self.vault);
        let vault = self.vault.clone();
        let mut run = self.sync.run.lock();
        let former = run.worker.take();
        run.worker = Some(spawn("sync end", move || {
            wait_for(former);
            link::forget_starts(&vault);
        })?);
        Ok(())
    }

    /// For the time that the app is in the background.
    pub fn pause_sync(&self, is_paused: bool) {
        let mut run = self.sync.run.lock();
        let Some(active) = &mut run.active else {
            return;
        };
        active.is_paused = is_paused;
        // What the app hears after it slept can have come in before.
        self.sync.notes.reached.lock().clear();
        match &active.stage {
            Stage::Running(sync) if is_paused => sync.pause(),
            Stage::Running(sync) => sync.resume(),
            Stage::Starting(_) => active.try_again(),
        }
    }

    /// Asks the server at once, also when an earlier try did not work.
    pub fn sync_now(&self) {
        if let Some(active) = &self.sync.run.lock().active {
            match &active.stage {
                Stage::Running(sync) => sync.sync_now(),
                Stage::Starting(_) => active.try_again(),
            }
        }
    }

    /// Has to have every note with text that is not on the disk yet, so that sync leaves its file
    /// alone.
    pub fn set_unsaved_notes(&self, notes: Vec<String>) -> Result<(), CoreError> {
        let notes = notes.iter().map(|note| parse(note));
        let notes = notes.collect::<Result<FxHashSet<_>, _>>()?;
        let before = std::mem::replace(&mut *self.sync.notes.unsaved.lock(), notes.clone());
        self.sync.notes.changed.notify_all();
        let has_waited = self.sync.with_sync(|sync| {
            let waiting = sync.status().waiting;
            before
                .difference(&notes)
                .any(|note| waiting.iter().any(|file| file.path == note.as_str()))
        });
        if has_waited.unwrap_or(false) {
            self.sync_now();
        }
        Ok(())
    }

    /// Save the note before. `None` syncs it like any other.
    pub fn set_live_role(&self, note: &str, role: Option<LiveRole>) -> Result<(), CoreError> {
        self.sync.notes.reached.lock().remove(&parse(note)?);
        let note = synced_path(note)?;
        let run = self.sync.run.lock();
        let mut live = self.sync.live.lock();
        match role {
            Some(role) => live.insert(note.clone(), role),
            None => live.remove(&note),
        };
        if let Some(Active {
            stage: Stage::Running(sync),
            ..
        }) = &run.active
        {
            set_live(sync, note, role);
        }
        Ok(())
    }

    /// The app heard something on the live connection of a note that this phone leads. The file of
    /// such a note is only sent when the connection is known to live.
    pub fn connection_heard(&self, note: &str) -> Result<(), CoreError> {
        let mut reached = self.sync.notes.reached.lock();
        reached.entry(parse(note)?).or_default().heard = Some(Instant::now());
        Ok(())
    }

    /// Takes the preferences as JSON, as `.pitaya/sync.json` has them, and writes them there.
    pub fn set_sync_preferences(&self, preferences: &str) -> Result<(), CoreError> {
        let preferences: SyncPreferences =
            serde_json::from_str(preferences).map_err(|error| failed(&error))?;
        if let Some(active) = &mut self.sync.run.lock().active {
            active.preferences.clone_from(&preferences);
            if let Stage::Running(sync) = &active.stage {
                let preferences = preferences.clone();
                drop(sync.run(move |engine| {
                    if let Err(error) = engine.set_preferences(preferences) {
                        log::error!("could not change what syncs: {error}");
                    }
                }));
            }
        }
        self.sync.access.lock().apply(&self.vault, &preferences);
        link::set_preferences(&self.vault, &preferences).map_err(|error| failed(&error))
    }

    pub fn conflict_texts(&self, note: &str) -> Result<ConflictTexts, CoreError> {
        let note = parse(note)?;
        let versions = self
            .sync
            .with_sync(|sync| sync.run(move |engine| engine.conflict_versions(&note)))?;
        let versions = answer(&versions)?.map_err(|error| failed(&error))?;
        let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
        Ok(ConflictTexts {
            local: text(versions.local),
            remote: text(versions.remote),
        })
    }

    pub fn resolve_conflict(&self, note: &str, kept: KeptSide) -> Result<(), CoreError> {
        let note = parse(note)?;
        let resolution = match kept {
            KeptSide::Local => Resolution::KeepLocal,
            KeptSide::Remote => Resolution::KeepRemote,
            KeptSide::Text { text } => Resolution::Use(text),
        };
        let resolved = self
            .sync
            .with_sync(|sync| sync.run(move |engine| engine.resolve(&note, resolution)))?;
        answer(&resolved)?.map_err(|error| failed(&error))
    }

    /// The versions of a file that the server still has.
    pub fn synced_versions(&self, path: &str) -> Result<Vec<SyncedVersion>, CoreError> {
        let versions = self.sync.history()?.versions(&parse(path)?)?.into_iter();
        let versions = versions.filter(|version| !version.is_purged);
        Ok(versions
            .map(|found| SyncedVersion {
                version: version(found.version),
                author_name: found.author_name,
                is_author_deleted: found.author_deleted,
                device_id: found.device_id.map(|device| device.as_str().to_owned()),
                device_name: found.device_name,
                created_at: found.created_at,
            })
            .collect())
    }

    pub fn read_synced_version(&self, path: &str, version: u32) -> Result<String, CoreError> {
        let bytes = self
            .sync
            .history()?
            .read(&parse(path)?, u64::from(version))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Gives a file the content of a version on the server, or without one the last content of a
    /// deleted file. The device sends it like any other change.
    pub fn restore_synced_version(
        &self,
        path: &str,
        version: Option<u32>,
    ) -> Result<(), CoreError> {
        let history = self.sync.history()?;
        let file = parse(path)?;
        let bytes = match version {
            Some(version) => history.read(&file, u64::from(version))?,
            None => history.read_latest(&file)?,
        };
        self.write_bytes(path, bytes)
    }

    pub fn deleted_files(&self) -> Result<Vec<DeletedFile>, CoreError> {
        let files = self.sync.history()?.deleted()?.into_iter();
        Ok(files
            .map(|(path, file)| DeletedFile {
                path: path.as_str().to_owned(),
                version: version(file.version),
                deleted_at: file.updated_at,
            })
            .collect())
    }

    /// `None` for a file that the server does not have.
    pub fn file_origin(&self, path: &str) -> Result<Option<FileOrigin>, CoreError> {
        let files: VaultFiles = self.sync.with_sync(|sync| sync.files().clone())?;
        let person = |id: Option<sync::UserId>| id.map(|id| id.as_str().to_owned());
        let file = files.info(&synced_path(path)?)?;
        Ok(file.map(|file| FileOrigin {
            created_at: file.created_at,
            created_by: person(file.created_by),
            edited_at: file.updated_at,
            edited_by: person(file.last_modified_by),
            device_id: file.last_device_id.map(|device| device.as_str().to_owned()),
        }))
    }
}

impl Drop for OpenVault {
    fn drop(&mut self) {
        self.sync.stop();
    }
}

impl Active {
    fn try_again(&self) {
        if self.again.send(()).is_err() {
            log::trace!("the worker of sync has ended");
        }
    }
}

fn wait_for(former: Option<JoinHandle<()>>) {
    if former.is_some_and(|former| former.join().is_err()) {
        log::error!("the last sync ended with a panic");
    }
}

fn answer<T>(asked: &Receiver<T>) -> Result<T, CoreError> {
    asked.recv_blocking().map_err(|_| CoreError::Failed {
        problem: Problem::Offline,
        reason: "sync ended meanwhile".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;
    use rusqlite::Connection;
    use serde_json::Value;
    use sync::ContentHash;
    use sync_client::SystemClock;
    use sync_test_server::{PlanLimits, Rules, TestServer};

    use super::*;
    use crate::{
        Protection,
        test_phone::{Keychain, connect},
    };

    const EMAIL: &str = "ada@example.org";
    const PASSWORD: &str = "a long password";
    const VAULT: &str = "0193d1c2-0000-7000-8000-000000000001";
    const PATIENCE: Duration = Duration::from_secs(20);

    #[derive(Default)]
    struct Heard(Mutex<Vec<Value>>);

    impl SyncListener for Heard {
        fn tell(&self, event: String) {
            self.0.lock().push(serde_json::from_str(&event).unwrap());
        }
    }

    impl Heard {
        fn last(&self, kind: &str) -> Value {
            let events = self.0.lock();
            let last = events.iter().rfind(|event| event["type"] == kind);
            last.cloned().unwrap_or_default()
        }
    }

    struct Phone {
        folder: tempfile::TempDir,
        vault: OpenVault,
        server: Arc<Server>,
        heard: Arc<Heard>,
    }

    impl Phone {
        fn new(server: &TestServer) -> Self {
            let core = connect(server, &Arc::new(Keychain::default()));
            let page = core.begin_sign_in(false).unwrap();
            let link = server.browse(&page, EMAIL, PASSWORD).unwrap();
            core.finish_sign_in(&link).unwrap();
            let folder = tempfile::tempdir().unwrap();
            Self {
                vault: OpenVault::new(folder.path().to_str().unwrap()).unwrap(),
                folder,
                server: Arc::new(core),
                heard: Arc::default(),
            }
        }

        fn start(&self, old_state: Option<String>) {
            let (server, heard) = (self.server.clone(), self.heard.clone());
            let started = self
                .vault
                .start_sync(server, VAULT.to_owned(), old_state, heard);
            started.unwrap();
        }

        fn write(&self, path: &str, text: &str) {
            self.vault.write_text(path, text, false).unwrap();
        }

        fn text(&self, path: &str) -> Option<String> {
            fs::read_to_string(self.folder.path().join(path)).ok()
        }

        fn status(&self) -> Value {
            self.heard.last("status")
        }
    }

    fn wait_until(what: &str, is_true: impl Fn() -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !is_true() {
            assert!(Instant::now() < deadline, "never happened: {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn server() -> TestServer {
        let server = TestServer::new(Arc::new(SystemClock));
        server.set_rules(Rules {
            leads_in: true,
            ..Rules::default()
        });
        server
    }

    fn two_phones(server: &TestServer) -> [Phone; 2] {
        let phones = [Phone::new(server), Phone::new(server)];
        let created =
            phones[0]
                .server
                .create_vault(VAULT.to_owned(), "Notes", Protection::Standard);
        created.unwrap();
        phones
    }

    #[test]
    fn two_phones_share_notes_and_decide_a_conflict() {
        let server = server();
        let phones = two_phones(&server);
        let [ada, bob] = &phones;
        ada.write("Plans/Trip.md", "one\n");
        ada.start(None);
        bob.start(None);
        wait_until("the first note arrives", || {
            bob.text("Plans/Trip.md").as_deref() == Some("one\n")
        });
        wait_until("both are up to date", || {
            phones.iter().all(|it| it.status()["phase"] == "upToDate")
        });
        assert_eq!(ada.status()["access"]["all"], true);
        wait_until("the app hears of the file", || {
            bob.heard.last("files")["changes"].is_array()
        });

        bob.vault
            .set_unsaved_notes(vec!["Plans/Trip.md".to_owned()])
            .unwrap();
        ada.write("Plans/Trip.md", "two\n");
        wait_until("sync waits for the open note", || {
            bob.status()["waiting"][0]["path"] == "Plans/Trip.md"
        });
        assert_eq!(bob.text("Plans/Trip.md").as_deref(), Some("one\n"));
        bob.write("Plans/Trip.md", "three\n");
        bob.vault.set_unsaved_notes(Vec::new()).unwrap();
        wait_until("the conflict is told", || {
            bob.heard.last("details")["conflicts"][0] == "Plans/Trip.md"
        });
        let texts = bob.vault.conflict_texts("Plans/Trip.md").unwrap();
        assert_eq!(
            (texts.local.as_str(), texts.remote.as_str()),
            ("three\n", "two\n")
        );
        bob.vault
            .resolve_conflict("Plans/Trip.md", KeptSide::Local)
            .unwrap();
        wait_until("the decision arrives", || {
            ada.text("Plans/Trip.md").as_deref() == Some("three\n")
        });
        wait_until("the app hears of the new size", || {
            ada.heard.last("files")["changes"][0]["entry"]["size"] == 6.
        });
        let versions = ada.vault.synced_versions("Plans/Trip.md").unwrap();
        assert!(versions.len() >= 3);

        bob.vault.pause_sync(true);
        wait_until("bob is paused", || bob.status()["phase"] == "paused");
        ada.vault.delete("Plans/Trip.md").unwrap();
        wait_until("the server lists the deleted note", || {
            let deleted = ada.vault.deleted_files().unwrap();
            deleted.iter().any(|file| file.path == "Plans/Trip.md")
        });
        assert!(bob.text("Plans/Trip.md").is_some());
        bob.vault.pause_sync(false);
        wait_until("the deletion arrives", || {
            bob.text("Plans/Trip.md").is_none()
        });
        bob.vault
            .restore_synced_version("Plans/Trip.md", None)
            .unwrap();
        wait_until("the note is back", || {
            ada.text("Plans/Trip.md").as_deref() == Some("three\n")
        });
    }

    #[test]
    fn a_live_note_waits_until_its_connection_is_known_to_live() {
        let server = server();
        let [ada, bob] = &two_phones(&server);
        ada.write("note.md", "one\n");
        ada.start(None);
        bob.start(None);
        let has = |text| move || ada.text("note.md").as_deref() == Some(text);
        wait_until("bob has the note", || bob.text("note.md").is_some());

        bob.vault.connection_heard("note.md").unwrap();
        bob.vault
            .set_live_role("note.md", Some(LiveRole::Leader))
            .unwrap();
        bob.write("note.md", "two\n");
        thread::sleep(ON_THE_WAY + Duration::from_secs(2));
        assert!(has("one\n")(), "sent without a sign of the connection");
        wait_until("the file goes once the connection lives", || {
            bob.vault.connection_heard("note.md").unwrap();
            has("two\n")()
        });

        bob.write("note.md", "three\n");
        thread::sleep(ON_THE_WAY + Duration::from_secs(2));
        assert!(has("two\n")(), "sent with the sign of an earlier text");
        bob.vault.set_live_role("note.md", None).unwrap();
        wait_until("the file goes when the note is left", has("three\n"));
    }

    #[test]
    fn what_has_no_room_on_the_server_waits_until_there_is() {
        let server = server();
        let [ada, bob] = &two_phones(&server);
        let allow = |bytes| {
            server.set_rules(Rules {
                plan_limits: Some(PlanLimits {
                    bytes,
                    vaults: 3,
                    devices: 5,
                }),
                ..Rules::default()
            });
        };
        allow(500);
        let long = "word ".repeat(300);
        ada.write("long.md", &long);
        ada.start(None);
        bob.start(None);
        wait_until("ada hears of the full vault", || {
            ada.status()["isFull"] == true
        });
        assert_eq!(ada.status()["problem"], Value::Null);
        let longer = format!("{long}more\n");
        ada.write("long.md", &longer);
        assert_eq!(bob.text("long.md"), None);

        allow(1 << 20);
        ada.vault.sync_now();
        wait_until("the note arrives", || {
            bob.text("long.md").as_ref() == Some(&longer)
        });
        wait_until("the vault is no longer full", || {
            ada.status()["isFull"] == false
        });
    }

    #[test]
    fn what_a_person_may_change_is_known_before_sync_connects() {
        let server = server();
        let [ada, mut bob] = two_phones(&server);
        let id = VaultId::new(VAULT.to_owned());
        let limit_to = |access| server.set_access(&id, EMAIL, access);
        let can_only_read = || Access::Limited {
            base: sync::AccessLevel::View,
            rules: Vec::new(),
        };
        let state = bob.folder.path().with_extension("state.json");
        let reopen = |bob: &mut Phone| {
            bob.vault.stop_sync(false).unwrap();
            let location = bob.folder.path().to_str().unwrap();
            let elsewhere = tempfile::tempdir().unwrap();
            bob.vault = OpenVault::new(elsewhere.path().to_str().unwrap()).unwrap();
            wait_until("the vault opens again", || OpenVault::new(location).is_ok());
            bob.vault = OpenVault::new(location).unwrap();
            bob.vault.follow_known_access(state.to_str().unwrap());
        };
        let is_up_to_date = |phone: &Phone, all: bool| {
            let status = phone.status();
            status["phase"] == "upToDate" && status["access"]["all"] == all
        };
        let config = format!(r#"{{"config":{{"remoteVaultId":"{VAULT}","enabled":true}}}}"#);
        fs::write(bob.folder.path().join(".pitaya/sync.json"), config).unwrap();
        bob.vault.follow_known_access(state.to_str().unwrap());
        ada.write("note.md", "one\n");
        ada.start(None);
        wait_until("ada is up to date", || is_up_to_date(&ada, true));

        limit_to(can_only_read());
        bob.start(None);
        wait_until("bob can only read", || is_up_to_date(&bob, false));
        reopen(&mut bob);
        let refused = bob.vault.write_text("note.md", "two\n", true);
        assert!(refused.is_err());
        assert!(bob.vault.known_access().unwrap().unwrap().contains("view"));

        limit_to(Access::Full);
        bob.heard.0.lock().clear();
        bob.start(None);
        wait_until("bob can write again", || is_up_to_date(&bob, true));
        bob.write("note.md", "three\n");
        wait_until("the note arrives", || {
            ada.text("note.md").as_deref() == Some("three\n")
        });
        reopen(&mut bob);
        bob.write("note.md", "four\n");

        limit_to(can_only_read());
        bob.start(None);
        wait_until("the change is undone", || {
            bob.text("note.md").as_deref() == Some("three\n")
        });
        wait_until("bob is told", || {
            let events = bob.heard.0.lock();
            let mut told = events
                .iter()
                .filter_map(|event| event["activities"].as_array())
                .flatten();
            told.any(|activity| activity["kind"] == "restored")
        });
        let versions = bob.vault.versions("note.md").unwrap();
        let mut texts = versions
            .iter()
            .map(|version| bob.vault.read_version("note.md", &version.id).unwrap());
        assert!(texts.any(|text| text == "four\n"));
    }

    #[test]
    fn a_phone_goes_on_when_the_server_answers_again() {
        let server = server();
        let [ada, bob] = &two_phones(&server);
        ada.write("note.md", "one\n");
        ada.start(None);
        wait_until("ada is up to date", || ada.status()["phase"] == "upToDate");
        let device = bob.server.device_id().unwrap();
        server.set_offline(&device, true);
        bob.start(None);
        wait_until("bob is offline", || {
            bob.status()["problem"]["kind"] == "offline"
        });
        bob.write("other.md", "two\n");
        server.set_offline(&device, false);
        bob.vault.sync_now();
        wait_until("both have both notes", || {
            ada.text("other.md").is_some() && bob.text("note.md").is_some()
        });
        bob.vault.stop_sync(false).unwrap();
        bob.start(None);
        ada.write("note.md", "three\n");
        wait_until("a second start goes on", || {
            bob.text("note.md").as_deref() == Some("three\n")
        });
    }

    #[test]
    fn an_earlier_state_that_cannot_be_read_is_kept() {
        let server = server();
        let [ada, _] = &two_phones(&server);
        let state = ada.folder.path().with_extension("db");
        fs::write(&state, "not a database, but the only copy").unwrap();
        ada.start(Some(state.to_str().unwrap().to_owned()));
        wait_until("ada is up to date", || ada.status()["phase"] == "upToDate");
        assert!(!state.exists());
        let kept = fs::read_to_string(state.with_extension("db.unreadable")).unwrap();
        assert_eq!(kept, "not a database, but the only copy");
    }

    #[test]
    fn what_the_earlier_app_deleted_stays_deleted() {
        let server = server();
        let [ada, bob] = &two_phones(&server);
        for note in ["queued.md", "missing.md", "changed.md", "kept.md"] {
            ada.write(note, "one\n");
        }
        ada.write("old name.md", "renamed\n");
        ada.start(None);
        wait_until("ada is up to date", || ada.status()["phase"] == "upToDate");

        let state = bob.folder.path().with_extension("db");
        let connection = Connection::open(&state).unwrap();
        connection
            .execute_batch(
                "PRAGMA journal_mode = WAL;
                 CREATE TABLE fileState (filePath TEXT PRIMARY KEY, localHash TEXT,
                     remoteHash TEXT, ancestorHash TEXT, localMtime INTEGER, localSize INTEGER,
                     syncStatus TEXT NOT NULL, serverVersion INTEGER);
                 CREATE TABLE queue (id TEXT PRIMARY KEY, opKey TEXT NOT NULL,
                     opType TEXT NOT NULL, op TEXT NOT NULL, sourceEventId TEXT,
                     priority INTEGER NOT NULL, retryCount INTEGER NOT NULL DEFAULT 0,
                     createdAt INTEGER NOT NULL, nextRetryAt INTEGER);
                 INSERT INTO queue (id, opKey, opType, op, priority, createdAt) VALUES
                     ('1', 'a', 'deleteRemote', '{\"path\":\"queued.md\"}', 0, 0),
                     ('2', 'b', 'renameRemote',
                         '{\"oldPath\":\"old name.md\",\"newPath\":\"new name.md\"}', 0, 0);
                 PRAGMA user_version = 4;",
            )
            .unwrap();
        let mut insert = connection
            .prepare("INSERT INTO fileState VALUES (?1, ?2, ?2, ?2, 0, 0, 'synced', 1)")
            .unwrap();
        for (note, text) in [
            ("queued.md", "one\n"),
            ("missing.md", "one\n"),
            ("changed.md", "zero\n"),
            ("kept.md", "one\n"),
            ("old name.md", "renamed\n"),
        ] {
            let hash = ContentHash::of(text.as_bytes()).to_string();
            insert.execute([note, &hash]).unwrap();
        }
        drop(insert);
        drop(connection);
        bob.write("kept.md", "one\n");
        bob.write("new name.md", "renamed\n");
        bob.start(Some(state.to_str().unwrap().to_owned()));

        let notes = |phone: &Phone| {
            let entries = phone.vault.entries().unwrap();
            let paths = entries.into_iter().map(|entry| entry.path);
            paths.collect::<Vec<_>>()
        };
        let expected = ["changed.md", "kept.md", "new name.md"];
        for phone in [ada, bob] {
            wait_until("only what was deleted is gone", || notes(phone) == expected);
        }
        assert!(!state.exists());
    }
}
