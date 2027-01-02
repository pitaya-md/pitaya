use language::{in_every_language, tr};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime},
};

use rustc_hash::{FxHashMap, FxHashSet};
use sync::{
    Access, ContentHash, PathRule, PathSet, PublicKey, SyncPath, SyncPreferences, SyncRules,
    UserId,
    wire::{Capabilities, RemoteFile, VaultOverview},
};
use sync_client::{Error as ServerError, VaultFiles};
use vault::{Revision, Snapshot, Vault, VaultPath};

use crate::{
    Activity, ActivityKind, ChangedKey, Error, Phase, Problem, Status, WaitingFile,
    arrivals::Unsynced,
    borrowed_vault::BorrowedVault,
    error::Result,
    likeness::Lines,
    live::Live,
    local::moved_entries,
    local::{Local, Place},
    room_text::RoomText,
    status::NAMED_FILES,
    store::{FileRecord, Mark, PlannedWrite, Store, Todo, milliseconds, time},
    trades::{Closed, Held},
    written_again::Absences,
};

/// An edit waits this long for the next one, so that typing does not make a version for each pause.
pub(crate) const QUIET: Duration = Duration::from_secs(3);
/// Clocks are set right by a little all the time.
const CLOCK_TOLERANCE: Duration = Duration::from_secs(5);
const LONGEST_QUIET: Duration = Duration::from_secs(15);
const SERVER_LOOK: Duration = Duration::from_secs(30);
/// While the server tells about changes by itself.
const SERVER_LOOK_WHILE_LISTENING: Duration = Duration::from_secs(5 * 60);
const CONFIG_LOOK: Duration = Duration::from_secs(30);
const RECENT_ACCESS: Duration = Duration::from_secs(10);
const ACCESS_LOOK: Duration = Duration::from_secs(10 * 60);
const FULL_COMPARISON: Duration = Duration::from_secs(24 * 60 * 60);
const CURSOR_REPORT: Duration = Duration::from_secs(5 * 60);
pub(crate) const LONGEST_RETRY: Duration = Duration::from_secs(5 * 60);
/// For problems that a person has to solve.
pub(crate) const PATIENT_RETRY: Duration = Duration::from_secs(60 * 60);
const FILE_RETRIES: [u64; 6] = [30, 120, 600, 1800, 7200, 21600];
/// Someone may make space on another computer, which this one does not hear of.
const LONGEST_FULL_RETRY: Duration = Duration::from_secs(1800);
pub(crate) const QUICK_ATTEMPTS: u32 = 3;
const FILES_AT_ONCE: usize = 50;

/// Tells which notes hold text that is not on disk yet.
pub trait OpenNotes: Send {
    fn has_unsaved(&self, note: &VaultPath) -> bool;

    /// Asks for the text of a note on disk, without waiting for a pause in typing, and gives the
    /// app a moment for it.
    fn save(&self, note: &VaultPath);

    /// Whether everything in the file of a note that is shared live reached the others. The app gets
    /// a moment for the answer. A connection can end without a word, so only an answer of the server
    /// that came after the text was sent counts.
    fn has_reached_others(&self, note: &VaultPath, file: Revision) -> bool;
}

/// For a vault that nothing edits while it syncs.
pub struct NoOpenNotes;

impl OpenNotes for NoOpenNotes {
    fn has_unsaved(&self, _: &VaultPath) -> bool {
        false
    }

    fn save(&self, _: &VaultPath) {}

    fn has_reached_others(&self, _: &VaultPath, _: Revision) -> bool {
        true
    }
}

pub struct EngineOptions {
    pub vault: Vault,
    pub files: VaultFiles,
    pub preferences: SyncPreferences,
    pub notes: Box<dyn OpenNotes>,
    pub uploads_at_once: usize,
}

/// Syncs one vault in small steps. It blocks on the disk and on the network.
pub struct Engine {
    pub(crate) vault: BorrowedVault,
    pub(crate) vault_id: String,
    pub(crate) files: VaultFiles,
    pub(crate) store: Store,
    pub(crate) notes: Box<dyn OpenNotes>,
    pub(crate) preferences: SyncPreferences,
    pub(crate) rules: SyncRules,
    /// The files of the vault as of the last event. A name that is not in it can come from a rename
    /// that the rules do not follow yet.
    pub(crate) heard: Snapshot,
    pub(crate) access: Option<Access>,
    pub(crate) overview: Option<Arc<VaultOverview>>,
    pub(crate) changed_keys: Vec<ChangedKey>,
    /// The members who got the vault key from this device, until the server says so.
    pub(crate) shared_keys: FxHashMap<UserId, (PublicKey, SystemTime)>,
    pub(crate) limits: Option<Capabilities>,
    pub(crate) uploads_at_once: usize,
    pub(crate) has_batches: bool,
    /// What the last list said about files that are still to be compared. `None` stands for a file
    /// that was not in it.
    pub(crate) index: FxHashMap<SyncPath, Option<RemoteFile>>,
    /// Files with a new name on the server that were gone from there, until the changes say why.
    pub(crate) asked_again: PathSet,
    pub(crate) unsynced: Unsynced,
    pub(crate) live: FxHashMap<SyncPath, Live>,
    /// The lines that shared files had here, also those that someone deleted.
    pub(crate) live_lines: FxHashMap<SyncPath, FxHashSet<Vec<u8>>>,
    /// The lines that shared files had while this computer was away from the others, and the most
    /// copies of each one.
    pub(crate) missed_lines: FxHashMap<SyncPath, FxHashMap<Vec<u8>, usize>>,
    /// The texts that shared files had here, from their sessions, until the file is compared.
    pub(crate) held_texts: FxHashMap<SyncPath, Vec<ContentHash>>,
    /// What shared files had here since this computer is with the others without a break.
    pub(crate) room_texts: FxHashMap<SyncPath, RoomText>,
    /// What went away in shared files since the version that they are based on.
    pub(crate) absences: FxHashMap<SyncPath, Absences>,
    /// The version of the server that each guess of a common text was made for.
    pub(crate) guessed_starts: FxHashMap<SyncPath, u64>,
    /// The names that shared files had, with the ones that came after them.
    pub(crate) live_names: FxHashMap<SyncPath, SyncPath>,
    /// The names that files had before a rename from elsewhere, by the new ones.
    pub(crate) names_before: FxHashMap<VaultPath, VaultPath>,
    /// The new and the old names of files renamed like elsewhere, until the vault reports them.
    pub(crate) unheard_renames: FxHashSet<(VaultPath, VaultPath)>,
    /// The folders whose rule the next rename copies to another one, and those where one did.
    pub(crate) carrying: Vec<(String, String)>,
    pub(crate) carried: FxHashSet<(String, String)>,
    /// Files that got a place with fewer readers by a rename from here.
    pub(crate) arrived: FxHashSet<SyncPath>,
    /// When an engine last was up to date with this vault before this one started.
    pub(crate) unheard_since: Option<SystemTime>,
    /// Texts of files that are gone, to find out whether they are elsewhere now.
    pub(crate) gone_texts: FxHashMap<ContentHash, Option<Lines>>,
    pub(crate) needs_scan: bool,
    halt: Arc<AtomicBool>,
    is_paused: bool,
    is_listening: bool,
    pub(crate) server_due: SystemTime,
    config_due: SystemTime,
    pub(crate) access_due: SystemTime,
    report_due: SystemTime,
    failures: u32,
    /// A wait that the server asked for is no problem.
    interrupted: Option<(Option<Problem>, SystemTime)>,
    /// A file that changes again is still one file.
    done: PathSet,
    /// The server takes no uploads until then.
    pub(crate) uploads_due: SystemTime,
    /// The smallest file that did not fit into the vault, and until when to believe it.
    pub(crate) too_large: Option<(u64, SystemTime)>,
    /// Whether what did not fit is tried again once everything else is done.
    pub(crate) has_new_space: bool,
    pub(crate) lost: usize,
    pub(crate) held: Vec<Held>,
    /// Files that wait, because one of them can be a restricted file that moved.
    pub(crate) unclear: PathSet,
    pub(crate) closed: Vec<Closed>,
    /// Rules of comments that let more people in than the server does, seen the last time.
    pub(crate) opening: Vec<PathRule>,
    /// The last time that the engine saw on the clock.
    last_seen: SystemTime,
    /// Whether the server was asked since everything was last in sync.
    has_asked: bool,
    last_synced: Option<SystemTime>,
}

/// What became of one file.
#[derive(Clone, Debug)]
pub(crate) enum Outcome {
    Done,
    /// Something changed meanwhile, so it has to be compared again.
    Again,
    /// It cannot sync for a reason that a person can read.
    Later(String),
    /// The server takes it only then.
    Until(SystemTime),
}

impl Todo {
    pub fn new(now: SystemTime, asks_server: bool) -> Self {
        Self {
            asks_server,
            attempts: 0,
            first: now,
            due: now,
            reason: None,
        }
    }
}

impl Engine {
    pub fn open(options: EngineOptions) -> Result<Self> {
        let vault = options.vault;
        let info = vault.info()?;
        let mut store = Store::open(&vault)?;
        let preferences = options.preferences.normalized();
        let target = format!(
            "{} {}",
            options.files.client().server(),
            options.files.vault()
        );
        match store.fact("target")? {
            Some(known) if known == target => {}
            Some(_) => store.start_over()?,
            None => {}
        }
        store.set_fact("target", &target)?;
        let now = options.files.client().clock().now();
        let last_synced = store
            .fact("synced")?
            .and_then(|text| text.parse().ok())
            .map(time);
        let uploads_due = store
            .fact("uploads due")?
            .and_then(|text| text.parse().ok())
            .map_or(now, time);
        let unsynced = Unsynced::saved_in(&store, &preferences)?;
        let mut engine = Self {
            heard: vault.snapshot(),
            vault: BorrowedVault::new(vault),
            vault_id: info.id,
            files: options.files,
            store,
            notes: options.notes,
            rules: SyncRules::new(preferences.clone()),
            preferences,
            access: None,
            overview: None,
            changed_keys: Vec::new(),
            shared_keys: FxHashMap::default(),
            limits: None,
            uploads_at_once: options.uploads_at_once.max(1),
            has_batches: true,
            index: FxHashMap::default(),
            asked_again: PathSet::default(),
            unsynced,
            live: FxHashMap::default(),
            live_lines: FxHashMap::default(),
            missed_lines: FxHashMap::default(),
            held_texts: FxHashMap::default(),
            room_texts: FxHashMap::default(),
            absences: FxHashMap::default(),
            guessed_starts: FxHashMap::default(),
            live_names: FxHashMap::default(),
            names_before: FxHashMap::default(),
            unheard_renames: FxHashSet::default(),
            carrying: Vec::new(),
            carried: FxHashSet::default(),
            arrived: FxHashSet::default(),
            unheard_since: last_synced,
            gone_texts: FxHashMap::default(),
            needs_scan: true,
            halt: Arc::default(),
            is_paused: false,
            is_listening: false,
            server_due: now,
            config_due: now,
            access_due: now,
            report_due: now,
            failures: 0,
            interrupted: None,
            done: PathSet::default(),
            too_large: None,
            has_new_space: false,
            uploads_due: uploads_due.min(now + PATIENT_RETRY),
            lost: 0,
            held: Vec::new(),
            unclear: PathSet::default(),
            closed: Vec::new(),
            opening: Vec::new(),
            last_seen: last_synced.unwrap_or(now),
            has_asked: false,
            last_synced,
        };
        engine.recover()?;
        Ok(engine)
    }

    /// Does the next piece of work, and returns how long to wait when nothing happens meanwhile.
    pub fn tick(&mut self) -> Duration {
        if self.is_paused {
            return PATIENT_RETRY;
        }
        let now = self.now();
        if now + CLOCK_TOLERANCE < self.last_seen
            && let Err(error) = self.end_waits(now)
        {
            return self.interrupt(&error);
        }
        self.last_seen = now;
        if let Some((_, until)) = &self.interrupted
            && *until > now
        {
            return until.duration_since(now).unwrap_or_default();
        }
        match self.step() {
            Ok(()) => {
                self.failures = 0;
                self.interrupted = None;
                self.next_due()
                    .duration_since(self.now())
                    .unwrap_or_default()
            }
            Err(Error::Stopped) => Duration::ZERO,
            Err(error) => self.interrupt(&error),
        }
    }

    /// Ends every wait, because the clock went back, maybe by years. What waits until a time would
    /// wait all of that again.
    fn end_waits(&mut self, now: SystemTime) -> Result<()> {
        log::warn!("the clock of this computer went back");
        let todos = self.store.todos().iter();
        let waiting = todos.filter(|(_, todo)| todo.due > now || todo.first > now);
        let due = waiting.map(|(path, todo)| {
            let todo = Todo {
                first: todo.first.min(now),
                due: now,
                ..todo.clone()
            };
            (path.clone(), todo)
        });
        let (due, renames) = (due.collect(), self.store.renames().clone());
        self.store.take_changes(due, renames, &[])?;
        self.set_uploads_due(now)?;
        self.compare_everything_soon()?;
        self.interrupted = None;
        self.too_large = None;
        for due in [
            &mut self.server_due,
            &mut self.config_due,
            &mut self.access_due,
            &mut self.report_due,
        ] {
            *due = now;
        }
        self.shorten_live_waits(now);
        Ok(())
    }

    /// From now on the engine works only while someone else has the vault open.
    pub(crate) fn release_vault(&mut self) -> Option<Vault> {
        self.vault.take_owner()
    }

    pub fn files(&self) -> &VaultFiles {
        &self.files
    }

    /// Setting it stops the current step after the file that is being transferred. The next
    /// [`Engine::resume`] clears it.
    pub fn halt(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.halt)
    }

    pub(crate) fn check_halt(&self) -> Result<()> {
        if self.halt.load(Ordering::Acquire) {
            return Err(Error::Stopped);
        }
        Ok(())
    }

    fn step(&mut self) -> Result<()> {
        self.check_halt()?;
        self.check_vault()?;
        if self.needs_scan {
            self.scan()?;
        }
        let now = self.now();
        if self.access_due <= now {
            self.forget_access();
        }
        if self.is_comparison_due(now)? {
            self.compare_everything()?;
            self.has_asked = true;
        } else if self.server_due <= now {
            self.access()?;
            self.ask_for_changes()?;
            self.has_asked = true;
        }
        if self.config_due <= now {
            self.look_at_config()?;
        }
        let batch = self.next_batch();
        if !batch.is_empty() {
            self.ask_for_many(&batch)?;
            self.compare(batch)?;
        }
        // The comments of a note that got another name are not reported as changes, and are part of
        // the same round.
        if self.config_due <= self.now() {
            self.look_at_config()?;
        }
        self.learn_unsynced()?;
        if self.has_new_space && self.pending().next().is_none() {
            self.has_new_space = false;
            self.too_large = None;
            let waiting = self.full().cloned().collect();
            self.try_again(waiting)?;
        }
        if self.pending().next().is_none() {
            self.gone_texts.clear();
            self.finish_round()?;
        }
        Ok(())
    }

    fn is_comparison_due(&self, now: SystemTime) -> Result<bool> {
        let compared = self.store.fact("compared")?;
        let compared = compared.and_then(|text| text.parse().ok()).map(time);
        Ok(compared.is_none_or(|compared| {
            now.duration_since(compared)
                .is_ok_and(|age| age >= FULL_COMPARISON)
        }))
    }

    pub(crate) fn compare_everything_soon(&mut self) -> Result<()> {
        self.store.set_fact(
            "compared",
            &milliseconds(SystemTime::UNIX_EPOCH).to_string(),
        )
    }

    fn next_batch(&self) -> Vec<SyncPath> {
        let now = self.now();
        let mut due: Vec<_> = self
            .store
            .todos()
            .iter()
            .filter(|(_, todo)| todo.due <= now)
            .map(|(path, todo)| (!self.store.renames().contains_key(path), todo.due, path))
            .collect();
        due.sort_unstable();
        due.into_iter()
            .take(FILES_AT_ONCE)
            .map(|(.., path)| path.clone())
            .collect()
    }

    fn next_due(&self) -> SystemTime {
        self.store
            .todos()
            .values()
            .map(|todo| todo.due)
            .chain([self.server_due, self.config_due])
            .min()
            .unwrap_or(self.server_due)
    }

    fn finish_round(&mut self) -> Result<()> {
        if self.done.is_empty() && !self.has_asked {
            return Ok(());
        }
        self.has_asked = false;
        let now = self.now();
        if !self.done.is_empty() {
            self.done.clear();
            self.log(ActivityKind::Finished, "", "")?;
        }
        self.last_synced = Some(now);
        self.store
            .set_fact("synced", &milliseconds(now).to_string())?;
        if self.report_due <= now
            && let Some(cursor) = self.store.cursor()?
        {
            self.report_due = now + CURSOR_REPORT;
            if let Err(error) = self.files.report_cursor(cursor) {
                log::debug!("the server did not take the cursor: {error}");
            }
        }
        Ok(())
    }

    fn interrupt(&mut self, error: &Error) -> Duration {
        self.failures = self.failures.saturating_add(1);
        let problem = Problem::of(error);
        let backoff = || {
            let seconds = 1_u64 << (self.failures - 1).min(9);
            let jitter = self.spread() * u64::from(self.failures) % (seconds * 250 + 1);
            (Duration::from_secs(seconds) + Duration::from_millis(jitter)).min(LONGEST_RETRY)
        };
        let wait = match (&problem, error) {
            (_, Error::Server(ServerError::Busy { retry_after })) => {
                (*retry_after).max(Duration::from_secs(1))
            }
            (
                Some(
                    Problem::SignedOut
                    | Problem::KeysLocked
                    | Problem::NoAccess
                    | Problem::Plan(_)
                    | Problem::ServerTooOld
                    | Problem::AppTooOld
                    | Problem::WrongKey,
                ),
                _,
            ) => PATIENT_RETRY,
            _ => backoff(),
        };
        if matches!(problem, Some(Problem::NoAccess)) {
            self.forget_access();
        }
        // What was known of the server may not be true any more once it is back.
        if matches!(
            problem,
            Some(Problem::Offline | Problem::Untrusted(_) | Problem::Server(_))
        ) {
            self.server_due = self.now();
        }
        let known = self.interrupted.as_ref().map(|(known, _)| known);
        let is_new = problem.is_some() && known != Some(&problem);
        self.interrupted = Some((problem, self.now() + wait));
        log::info!("sync was interrupted: {error}");
        if is_new && let Err(error) = self.log(ActivityKind::Interrupted, "", &error.to_string()) {
            log::warn!("the interruption is missing in the log of the vault: {error}");
        }
        wait
    }

    /// A number that differs between devices, so that they do not all come back at once.
    fn spread(&self) -> u64 {
        self.vault_id
            .bytes()
            .fold(7, |sum: u64, byte| sum.wrapping_mul(31) + u64::from(byte))
            % 10_007
    }

    /// Finishes what a crash interrupted.
    fn recover(&mut self) -> Result<()> {
        for (path, write) in self.store.planned_writes()? {
            if let Place::At(place) = self.place(&path)
                && let Local::File(seen) = self.look(&place)
                && seen.hash == write.content
            {
                self.store.set_file(
                    &path,
                    FileRecord {
                        seen: Some(seen),
                        ..write.record
                    },
                )?;
            }
            self.note(&path, true)?;
            self.store.forget_write(&path)?;
        }
        self.recover_renames()
    }

    /// Notes that a file has to be compared as soon as possible.
    pub(crate) fn note(&mut self, path: &SyncPath, asks_server: bool) -> Result<()> {
        log::trace!("{path} has to be compared, with the server: {asks_server}");
        let mut todo = Todo::new(self.now(), asks_server);
        if let Some(known) = self.store.todos().get(path) {
            todo.asks_server |= known.asks_server;
            todo.first = known.first;
        }
        self.store.set_todo(path, todo)
    }

    /// Notes a change by a person, who may go on typing.
    pub(crate) fn note_edit(&mut self, path: &SyncPath) -> Result<()> {
        if self.rules.ignores_file(path.as_str()) {
            return Ok(());
        }
        let now = self.now();
        let mut todo = Todo::new(now, false);
        if let Some(known) = self.store.todos().get(path) {
            todo.asks_server = known.asks_server;
            if known.attempts == 0 {
                todo.first = known.first;
            }
        }
        todo.due = (now + QUIET).min(todo.first + LONGEST_QUIET).max(now);
        self.store.set_todo(path, todo)
    }

    pub(crate) fn again(&mut self, path: &SyncPath) -> Result<()> {
        self.finish(path, Outcome::Again)
    }

    pub(crate) fn finish(&mut self, path: &SyncPath, outcome: Outcome) -> Result<()> {
        log::trace!("{path}: {outcome:?}");
        let now = self.now();
        let known = self.store.todos().get(path).cloned();
        let mut todo = known.unwrap_or_else(|| Todo::new(now, true));
        match outcome {
            Outcome::Done => {
                self.done.insert(path.clone());
                let record = self.store.file(path);
                let is_settled = record.is_none_or(|record| record.conflict.is_none())
                    && !self.live.contains_key(path);
                self.release_starts(is_settled.then_some(path))?;
                if is_settled {
                    for mark in [Mark::Live, Mark::Adopted] {
                        if self.store.has_mark(path, mark)? {
                            self.store.unmark(path, mark)?;
                        }
                    }
                }
                self.store.finish_learned_rename(path)?;
                self.asked_again.swap_remove(path);
                return self.store.finish_todo(path);
            }
            Outcome::Again => {
                todo.attempts += 1;
                let slow = todo.attempts.saturating_sub(QUICK_ATTEMPTS).min(9);
                let wait = if slow == 0 { 0 } else { 1 << slow };
                todo.due = now + Duration::from_secs(wait).min(LONGEST_RETRY);
            }
            Outcome::Until(due) => {
                todo.due = due;
                todo.reason = None;
            }
            Outcome::Later(reason) => {
                let retry = usize::try_from(todo.attempts)
                    .unwrap_or(usize::MAX)
                    .min(FILE_RETRIES.len() - 1);
                todo.attempts += 1;
                let mut wait = Duration::from_secs(FILE_RETRIES[retry]);
                let is_full = says(&reason, &ServerError::VaultFull);
                if is_full || says(&reason, &ServerError::ServerFull) {
                    wait = wait.min(LONGEST_FULL_RETRY);
                }
                todo.due = now + wait;
                let is_told = is_full && self.is_full();
                if todo.reason.as_ref() != Some(&reason) && !is_told {
                    self.log(ActivityKind::Waiting, path.as_str(), &reason)?;
                }
                todo.reason = Some(reason);
            }
        }
        todo.asks_server = true;
        self.store.set_todo(path, todo)
    }

    /// Whether an open note has text that is not in its file. The app hears of a new name a moment
    /// after the rename, and until then it gives the old one.
    pub(crate) fn has_unsaved(&self, place: &VaultPath) -> bool {
        let is_unsaved_as = |old: &VaultPath| {
            self.notes.has_unsaved(old) && matches!(self.look(old), Local::Missing)
        };
        self.notes.has_unsaved(place) || self.names_before.get(place).is_some_and(is_unsaved_as)
    }

    /// Several people hardly ever all stop typing at once, so in a note that they share nothing
    /// from the server would come in for a long time.
    pub(crate) fn save_shared(&self, path: &SyncPath, place: &VaultPath) {
        if self.live.contains_key(path) && self.has_unsaved(place) {
            self.notes.save(place);
        }
    }

    /// Writes to the vault, unless the file no longer is what the engine saw. `base` is `None` for
    /// a new file.
    pub(crate) fn write(
        &mut self,
        path: &SyncPath,
        place: &VaultPath,
        base: Option<ContentHash>,
        content: &[u8],
        record: FileRecord,
    ) -> Result<Outcome> {
        if self.has_unsaved(place) {
            return Ok(Outcome::Later(
                tr!("it is open with unsaved changes").into(),
            ));
        }
        let hash = ContentHash::of(content);
        self.store.plan_write(
            path,
            &PlannedWrite {
                content: hash,
                record: record.clone(),
            },
        )?;
        self.now();
        let written = match base {
            None => self
                .vault
                .get()
                .and_then(|vault| vault.create(place, content)),
            Some(base) => {
                let current = self.vault.read_bytes(place);
                match current {
                    Ok(blob) if ContentHash::of(&blob.bytes) == base => self
                        .vault
                        .get()
                        .and_then(|vault| vault.replace(place, blob.revision, content)),
                    Ok(_) => {
                        self.store.forget_write(path)?;
                        return Ok(Outcome::Again);
                    }
                    Err(error) => Err(error),
                }
            }
        };
        self.now();
        let outcome = match written {
            Ok(saved) if saved.path == *place => {
                let seen = match self.look(place) {
                    Local::File(seen) if seen.hash == hash => Some(seen),
                    _ => None,
                };
                self.store.set_file(path, FileRecord { seen, ..record })?;
                self.report_config(place)?;
                Outcome::Done
            }
            Ok(_) | Err(vault::Error::AlreadyExists(_)) if self.looks_missing(path) => {
                Outcome::Later(tr!("a file with the same name in other letters is here").into())
            }
            Ok(_)
            | Err(
                vault::Error::AlreadyExists(_)
                | vault::Error::Conflict { .. }
                | vault::Error::NotFound(_),
            ) => Outcome::Again,
            Err(error) => Outcome::Later(error.to_string()),
        };
        self.store.forget_write(path)?;
        Ok(outcome)
    }

    /// Lets the app hear of settings and comments that came from another device.
    pub(crate) fn report_config(&self, place: &VaultPath) -> Result<()> {
        if place.is_config() {
            self.vault.get()?.report_config(place);
        }
        Ok(())
    }

    pub(crate) fn now(&self) -> SystemTime {
        self.files.client().clock().now()
    }

    pub(crate) fn log(&mut self, kind: ActivityKind, path: &str, detail: &str) -> Result<()> {
        let activity = Activity {
            at: self.now(),
            kind,
            path: path.to_owned(),
            detail: detail.to_owned(),
        };
        self.store.log(&activity)
    }

    pub(crate) fn schedule_server_look(&mut self) {
        let wait = if self.is_listening {
            SERVER_LOOK_WHILE_LISTENING
        } else {
            SERVER_LOOK
        };
        self.server_due = self.now() + wait;
    }

    /// What the person may do, as the server said it a moment ago.
    pub(crate) fn recent_access(&mut self) -> Result<Access> {
        if self.access_due + RECENT_ACCESS < self.now() + ACCESS_LOOK {
            self.forget_access();
        }
        self.access()
    }

    pub(crate) fn schedule_access(&mut self) {
        self.access_due = self.now() + ACCESS_LOOK;
    }

    pub(crate) fn schedule_config_look(&mut self) {
        self.config_due = self.now() + CONFIG_LOOK;
    }

    pub(crate) fn look_at_config_soon(&mut self) {
        self.config_due = self.now();
    }

    fn pending(&self) -> impl Iterator<Item = (&SyncPath, &Todo)> {
        let todos = self.store.todos().iter();
        todos.filter(|(path, todo)| todo.reason.is_none() && !self.is_left_to_others(path))
    }

    fn full(&self) -> impl Iterator<Item = &SyncPath> {
        let reasons = in_every_language(|| ServerError::VaultFull.to_string());
        let todos = self.store.todos().iter();
        todos
            .filter(move |(_, todo)| {
                (todo.reason.as_ref()).is_some_and(|reason| reasons.contains(reason))
            })
            .map(|(path, _)| path)
    }

    fn is_full(&self) -> bool {
        self.full().next().is_some()
    }

    fn try_again(&mut self, waiting: Vec<SyncPath>) -> Result<()> {
        let now = self.now();
        let todos = waiting.into_iter().map(|path| {
            let mut todo = Todo::new(now, true);
            if let Some(known) = self.store.todos().get(&path) {
                todo.first = known.first;
            }
            (path, todo)
        });
        let todos = todos.collect();
        let renames = self.store.renames().clone();
        self.store.take_changes(todos, renames, &[])
    }

    /// The server said that something changed.
    pub fn server_changed(&mut self) {
        self.server_due = self.now();
    }

    /// Whether [`Engine::server_changed`] is called for every change, so that asking for changes
    /// is only a precaution.
    pub fn set_listening(&mut self, is_listening: bool) {
        self.is_listening = is_listening;
        let is_back = matches!(
            self.interrupted,
            Some((
                Some(
                    Problem::Offline
                        | Problem::Untrusted(_)
                        | Problem::Server(_)
                        | Problem::NoAccess
                ),
                _
            ))
        );
        if is_listening && is_back {
            self.interrupted = None;
        }
        // The server can have come back from a backup.
        let wait = if is_listening {
            Duration::ZERO
        } else {
            SERVER_LOOK
        };
        self.server_due = self.server_due.min(self.now() + wait);
    }

    pub fn pause(&mut self) {
        self.is_paused = true;
    }

    pub fn resume(&mut self) {
        self.is_paused = false;
        self.halt.store(false, Ordering::Release);
        self.sync_now();
    }

    /// Tries everything again without waiting.
    pub fn sync_now(&mut self) {
        self.interrupted = None;
        self.failures = 0;
        self.server_due = self.now();
        self.config_due = self.now();
        let waits_for_server = |todo: &Todo| todo.due >= self.uploads_due;
        let waiting: Vec<_> = self
            .store
            .todos()
            .iter()
            .filter(|(_, todo)| todo.reason.is_some() || waits_for_server(todo))
            .map(|(path, _)| path.clone())
            .collect();
        if let Err(error) = self.set_uploads_due(self.now()) {
            log::warn!("uploads wait again after the next start: {error}");
        }
        self.too_large = None;
        if let Err(error) = self.try_again(waiting) {
            log::warn!("files that wait are tried again only later: {error}");
        }
    }

    pub fn set_preferences(&mut self, preferences: SyncPreferences) -> Result<()> {
        self.preferences = preferences.normalized();
        let rules = SyncRules::new(self.preferences.clone());
        self.store.doubt_files(|path| {
            rules.ignores_file(path.as_str()) || self.rules.ignores_file(path.as_str())
        })?;
        self.rules = rules;
        self.relearn_unsynced()?;
        self.compare_everything_soon()
    }

    /// What is excluded stays so when it gets another name.
    pub(crate) fn follow_excluded(&mut self, from: &VaultPath, to: &VaultPath) -> Result<()> {
        let mut preferences = self.preferences.clone();
        let moved = moved_entries(&self.heard, to);
        let moved = moved
            .iter()
            .map(|(rest, is_folder)| (rest.as_str(), *is_folder));
        if preferences.follow_move(from.as_str(), to.as_str(), moved) {
            self.set_preferences(preferences)?;
        }
        Ok(())
    }

    /// Whether files have another name here than on the server, which still has to hear of it.
    pub fn is_renaming(&self) -> bool {
        self.needs_scan || self.store.unsent_renames().next().is_some()
    }

    /// What the server has under this name, when nothing about the file is on its way in either
    /// direction. Nothing while sync is paused, and for a file that stays out of sync.
    pub fn settled_content(&self, path: &SyncPath) -> Option<ContentHash> {
        if self.is_paused || self.is_renaming() || self.rules.ignores_file(path.as_str()) {
            return None;
        }
        let record = self.store.file(path)?;
        let is_settled = record.version.is_some()
            && record.sent.is_none()
            && record.conflict.is_none()
            && !record.is_doubtful
            && !self.store.todos().contains_key(path);
        record.ancestor.filter(|_| is_settled)
    }

    pub fn status(&self) -> Status {
        let now = self.now();
        let is_syncing = self.pending().next().is_some();
        let pending: Vec<_> = self
            .pending()
            .map(|(path, _)| path)
            .filter(|path| !self.done.contains(*path))
            .collect();
        let phase = if self.is_paused {
            Phase::Paused
        } else if let Some((Some(problem), until)) = &self.interrupted {
            Phase::Interrupted {
                problem: problem.clone(),
                until: *until,
            }
        } else if self.uploads_due > now
            && is_syncing
            && self.pending().all(|(_, todo)| todo.due >= self.uploads_due)
        {
            Phase::Interrupted {
                problem: Problem::Busy,
                until: self.uploads_due,
            }
        } else if is_syncing || self.needs_scan || self.interrupted.is_some() {
            Phase::Syncing
        } else {
            Phase::UpToDate
        };
        let waiting = self.store.todos().iter().filter_map(|(path, todo)| {
            Some(WaitingFile {
                path: path.to_string(),
                reason: todo.reason.clone()?,
            })
        });
        Status {
            phase,
            pending: pending.len(),
            next: pending
                .iter()
                .take(NAMED_FILES)
                .map(ToString::to_string)
                .collect(),
            done: self.done.len(),
            is_full: self.is_full(),
            conflicts: self.conflicts().len(),
            waiting: waiting.collect(),
            lost: self.lost,
            closed: self.closed.clone(),
            held: self.held.clone(),
            last_synced: self.last_synced,
            overview: self.overview.clone(),
            changed_keys: self.changed_keys.clone(),
        }
    }

    /// What the app keeps in the state of sync under a name. It goes when the vault gets another
    /// link.
    pub fn remembered(&self, name: &str) -> Result<Option<String>> {
        self.store.fact(&format!("app {name}"))
    }

    pub fn remember(&mut self, name: &str, value: &str) -> Result<()> {
        self.store.set_fact(&format!("app {name}"), value)
    }

    /// What the server can do. It is asked once after each start.
    pub fn capabilities(&mut self) -> Result<&Capabilities> {
        let limits = match self.limits.take() {
            Some(limits) => limits,
            None => self.files.client().capabilities()?,
        };
        Ok(self.limits.insert(limits))
    }

    /// The latest entries of the log, newest first.
    pub fn activities(&self, limit: usize) -> Result<Vec<Activity>> {
        self.store.activities(limit)
    }
}

/// Whether `reason`, which may be from before the person chose another language, tells of `error`.
fn says(reason: &str, error: &ServerError) -> bool {
    in_every_language(|| error.to_string())
        .iter()
        .any(|told| told == reason)
}
