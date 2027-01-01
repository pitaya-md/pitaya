//! Shares an open note with the others who edit it. The rules are those of the desktop, in `collab`.
//! Here the view gives the turns: nothing else touches the text, and whatever the network or sync
//! say waits in an [`Inbox`] for the next one.

use std::{
    collections::{HashMap, VecDeque},
    mem,
    ops::Range,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

use collab::{
    Attempts, Edit, FileRole, LocalNote, MAX_NOTE_BYTES, Me, Reached, Selection, Session, Sharing,
    Status, Step,
};
use parking_lot::Mutex;
use sync::{
    ContentHash, SyncPath, UserId,
    collab::{CloseReason, ServerFrame},
};
use sync_client::{Room, RoomEvent, VaultFiles};
use sync_engine::LiveRole as EngineRole;
use vault::{Revision, Vault, VaultPath, VersionReason};

use crate::{
    CoreError, LiveRole, NoteUpdate, OpenNote, OpenVault,
    open_note::Shown,
    open_vault::parse,
    vault_sync::{Connection, SyncState, synced_path},
};

/// A phone keyboard loses a letter when the text changes under it, so what the others write waits for
/// a pause of the person here.
const TYPING_PAUSE: Duration = Duration::from_millis(500);
/// A keyboard that composes a word, as in Chinese, holds on to it for longer.
const COMPOSING_PAUSE: Duration = Duration::from_secs(5);
/// Somebody can type without a pause.
const LONGEST_HOLD: Duration = Duration::from_secs(10);
const RENAME_PAUSE: Duration = Duration::from_secs(1);
/// How long sync has to find the shared text among the versions of the file. It may be in the middle
/// of a long round.
const LONGEST_SEARCH: Duration = Duration::from_secs(5);
/// How long a cursor shows its name after it moved.
const NAMED_FOR: Duration = Duration::from_secs(3);
/// How many texts that went to the file are remembered. Sync can ask about one that is not the last.
const KNOWN_FILES: usize = 8;

/// Hears, from any thread, that [`LiveNote::turn`] has something to do.
#[uniffi::export(with_foreign)]
pub trait LiveNoteListener: Send + Sync {
    fn wake(&self);
}

/// Somebody else in the note, whose selection is in the text that the view shows.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LivePerson {
    pub name: String,
    pub color: u32,
    /// Where the selection began, in UTF-16 units.
    pub anchor: u32,
    /// Where the cursor is.
    pub head: u32,
    /// Whether the cursor moved a moment ago, so that its name shows.
    pub is_named: bool,
}

/// What the view has to do after a turn.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct LiveTurn {
    /// What others did, one after the other.
    pub updates: Vec<NoteUpdate>,
    pub people: Vec<LivePerson>,
    /// In how many milliseconds the next turn is due, if nothing happens before.
    pub wait: Option<u32>,
    /// Somebody else keeps the file from now on, or nobody does. The app saves the note, and then
    /// calls [`LiveNote::note_is_saved`] with this number.
    pub saves_for: Option<u32>,
    /// Whether text of the person here went to the history of the note, because the shared one took
    /// its place.
    pub has_set_text_aside: bool,
    /// Those that the history did not take, for the app to hold until it does.
    pub unkept_texts: Vec<String>,
}

/// The number of the last question. An answer to an older one, or to one of another note, comes too
/// late.
static ASKED: AtomicU32 = AtomicU32::new(0);

/// What a note hears from other threads.
pub(crate) enum Heard {
    SyncChanged,
    /// Whether the note can be shared, and the vault on the server then.
    Begun(u32, Option<VaultFiles>),
    /// Nothing when there is no connection. That also comes as an event.
    Opened(u32, Option<Room>),
    FromRoom(u32, RoomEvent),
    ServerAsked(u32, bool),
    FileLookedAt(u32, bool),
    Weighed(u32, bool),
    /// The engine asks whether the others have what is in the file. `answer` is dropped when not.
    ReachAsked {
        file: Revision,
        answer: mpsc::Sender<()>,
    },
}

/// Where a note hears what happens elsewhere.
pub(crate) struct Inbox {
    pub note: VaultPath,
    path: SyncPath,
    /// `None` once the note is closed.
    heard: Mutex<Option<Vec<Heard>>>,
    /// Whether the view knows that something waits.
    is_awake: AtomicBool,
    /// The number of the connection that the note wants.
    door: AtomicU32,
    listener: Arc<dyn LiveNoteListener>,
}

impl Inbox {
    /// Returns whether the note still listens.
    pub fn tell(&self, heard: Heard) -> bool {
        match &mut *self.heard.lock() {
            Some(waiting) => waiting.push(heard),
            None => return false,
        }
        if !self.is_awake.swap(true, Ordering::AcqRel) {
            self.listener.wake();
        }
        true
    }

    fn take(&self) -> Vec<Heard> {
        self.is_awake.store(false, Ordering::Release);
        self.heard
            .lock()
            .as_mut()
            .map(mem::take)
            .unwrap_or_default()
    }

    fn close(&self) -> Vec<Heard> {
        self.heard.lock().take().unwrap_or_default()
    }

    fn number(&self) -> u32 {
        ASKED.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// Says something in any case, also when whoever should answer is gone.
struct Answer {
    inbox: Weak<Inbox>,
    heard: Option<Heard>,
}

impl Answer {
    fn new(inbox: &Arc<Inbox>, otherwise: Heard) -> Self {
        Self {
            inbox: Arc::downgrade(inbox),
            heard: Some(otherwise),
        }
    }

    fn give(mut self, heard: Heard) -> bool {
        self.heard = None;
        let inbox = self.inbox.upgrade();
        inbox.is_some_and(|inbox| inbox.tell(heard))
    }

    fn take_back(mut self) {
        self.heard = None;
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        if let (Some(inbox), Some(heard)) = (self.inbox.upgrade(), self.heard.take()) {
            inbox.tell(heard);
        }
    }
}

/// An open note, while others may edit it too. Like those of [`OpenNote`], its calls belong on the
/// thread of the view.
#[derive(uniffi::Object)]
pub struct LiveNote {
    state: Mutex<State>,
}

struct State {
    vault: Vault,
    sync: Arc<SyncState>,
    note: Arc<OpenNote>,
    inbox: Arc<Inbox>,
    me: Me,
    /// The text that the session and the view both have.
    shown: Shown,
    part: Part,
    attempts: Attempts,
    retry_at: Option<Instant>,
    /// Whether something changed since the note last asked to be shared.
    wants_to_join: bool,
    was_online: bool,
    /// What the others did while the person here types.
    held: VecDeque<Heard>,
    held_since: Option<Instant>,
    last_key: Option<Instant>,
    /// What sync hears once the file has the text, each with its number.
    roles: VecDeque<(u32, Told)>,
    /// Whether the view knows the last one.
    has_told_roles: bool,
    files: VecDeque<Revision>,
    reached: Arc<Mutex<Reached<Revision>>>,
    places: Places,
    updates: Vec<NoteUpdate>,
    has_set_text_aside: bool,
    unkept_texts: Vec<String>,
}

enum Part {
    Apart,
    Asking { number: u32, known: Shown },
    Joined(Box<Joined>),
}

struct Joined {
    sharing: Sharing,
    files: VaultFiles,
    /// The number of the last connection.
    door: u32,
    /// Whether it is known if there is a room. What comes from it waits for that.
    has_opened: bool,
    room: Option<Room>,
    leaves_stamps: bool,
    question: Option<u32>,
    look: Option<u32>,
    weighing: Option<Weighing>,
}

struct Weighing {
    number: u32,
    shared: String,
    until: Instant,
}

/// Where the others are, and when each of them moved last.
struct Places {
    text: Shown,
    moved: HashMap<String, (Selection, Instant)>,
}

#[uniffi::export]
impl OpenVault {
    /// Shares a note of this vault from now on, whenever there is a connection. `id` and `name` are
    /// those of the account.
    pub fn share_note(
        &self,
        path: &str,
        note: Arc<OpenNote>,
        id: String,
        name: String,
        listener: Arc<dyn LiveNoteListener>,
    ) -> Result<LiveNote, CoreError> {
        let inbox = Arc::new(Inbox {
            note: parse(path)?,
            path: synced_path(path)?,
            heard: Mutex::new(Some(vec![Heard::SyncChanged])),
            is_awake: AtomicBool::new(true),
            door: AtomicU32::new(0),
            listener,
        });
        self.sync.follow(&inbox);
        let shown = note.shown();
        Ok(LiveNote {
            state: Mutex::new(State {
                vault: self.vault.clone(),
                sync: Arc::clone(&self.sync),
                inbox,
                me: Me {
                    id: UserId::new(id),
                    name,
                    avatar_url: None,
                    syncs_files: true,
                },
                part: Part::Apart,
                attempts: Attempts::default(),
                retry_at: None,
                wants_to_join: true,
                was_online: false,
                held: VecDeque::new(),
                held_since: None,
                last_key: None,
                roles: VecDeque::new(),
                has_told_roles: true,
                files: VecDeque::from([revision(&shown)]),
                reached: Arc::default(),
                places: Places {
                    text: shown.clone(),
                    moved: HashMap::new(),
                },
                updates: Vec::new(),
                has_set_text_aside: false,
                unkept_texts: Vec::new(),
                shown,
                note,
            }),
        })
    }
}

#[uniffi::export]
impl LiveNote {
    /// Hands the others what changed in the note, and takes what they did. The view calls it after
    /// every change of the text or the cursor, when it is woken, and when a turn is due.
    ///
    /// `is_composing` says that the keyboard would lose its word. `is_last` says that the text is about
    /// to be compared with something or to leave the screen, so nothing of the others waits any more.
    pub fn turn(&self, is_composing: bool, is_last: bool) -> LiveTurn {
        let now = Instant::now();
        let mut state = self.state.lock();
        state.tell_others(now);
        let heard = state.inbox.take();
        for heard in heard {
            state.hear(heard, now);
        }
        if let Some(opens) = state.opens_at(is_composing)
            && (is_last || opens <= now)
        {
            state.hear_others(now);
        }
        state.tell_cursor(now);
        state.work(now);
        state.try_to_join(now);
        state.end_turn(is_composing, now)
    }

    /// The app saved the note after the turn that gave `number`.
    pub fn note_is_saved(&self, number: u32) {
        let mut state = self.state.lock();
        state.tell_roles(number);
        state.wants_to_join = true;
    }

    /// The app calls this after a turn, before it writes the text of now into the file.
    pub fn is_being_saved(&self) -> SavedNote {
        let mut state = self.state.lock();
        state.remember_file();
        let may_write = state.vault.may_write(&state.inbox.note);
        match &state.part {
            Part::Joined(joined) => SavedNote {
                may_write: may_write
                    && (joined.sharing.session.can_write() || !joined.sharing.session.is_ready()),
                leaves_stamps: joined.leaves_stamps,
            },
            Part::Apart | Part::Asking { .. } => SavedNote {
                may_write,
                leaves_stamps: false,
            },
        }
    }

    /// The note took the text of the file with [`OpenNote::reload`]. The next turn hands it on.
    pub fn has_file(&self) {
        let mut state = self.state.lock();
        state.remember_file();
        state.wants_to_join = true;
    }

    /// Ends the sharing. The file already has the text.
    pub fn stop_sharing(&self) {
        let now = Instant::now();
        let mut state = self.state.lock();
        state.tell_others(now);
        state.leave(now);
        state.tell_roles(u32::MAX);
        // It can have asked to be shared a moment ago.
        let has_begun = |heard: &Heard| matches!(heard, Heard::Begun(_, Some(_)));
        if state.inbox.close().iter().any(has_begun) {
            state.sync.set_role(state.inbox.path.clone(), None);
        }
    }
}

impl Drop for LiveNote {
    fn drop(&mut self) {
        self.stop_sharing();
    }
}

/// How the app writes a live note into its file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct SavedNote {
    /// Without it only what the person here wrote goes to the file, which refuses it.
    pub may_write: bool,
    /// Whether another device says in the file who edited the note and when.
    pub leaves_stamps: bool,
}

/// Blocks for as long as a request takes.
fn in_background(work: impl FnOnce() + Send + 'static) {
    let thread = thread::Builder::new().name("live note".to_owned());
    if let Err(error) = thread.spawn(work) {
        log::warn!("no thread for a live note: {error}");
    }
}

/// Under a name that the server does not have yet, nobody else would be there. Returns whether the
/// note still wants the connection.
fn wait_for_names(sync: &Weak<SyncState>, inbox: &Weak<Inbox>, door: u32) -> bool {
    loop {
        let (Some(sync), Some(inbox)) = (sync.upgrade(), inbox.upgrade()) else {
            return false;
        };
        if inbox.door.load(Ordering::Relaxed) != door {
            return false;
        }
        let (answer, answered) = mpsc::channel();
        sync.ask(move |engine, _| {
            if answer.send(engine.is_renaming()).is_err() {
                log::trace!("a note no longer waits for its name");
            }
        });
        if answered.recv() == Ok(false) {
            return true;
        }
        drop((sync, inbox));
        thread::sleep(RENAME_PAUSE);
    }
}

/// Someone may have moved the note or deleted it. Under its old name, the changes from here would make
/// another one.
fn is_gone(files: &VaultFiles, path: &SyncPath) -> bool {
    let there = files.info(path);
    there.is_ok_and(|there| there.is_none_or(|there| there.deleted))
}

/// Where a place is after `changes`, which were made before it or around it.
fn follow(changes: &[(Range<usize>, String)], offset: usize) -> usize {
    let before = changes.iter().take_while(|(range, _)| range.start < offset);
    before.fold(offset, |moved, (range, text)| {
        moved - (range.end.min(offset) - range.start) + text.len()
    })
}

impl Joined {
    fn hear_room(&mut self, event: RoomEvent, now: Instant) -> Vec<Edit> {
        let session = &mut self.sharing.session;
        match event {
            RoomEvent::Message(message) => session.receive_message(message, now),
            RoomEvent::Frame {
                op,
                sender,
                payload,
            } => {
                let frame = ServerFrame {
                    op,
                    sender: &sender,
                    payload: &payload,
                };
                session.receive_frame(frame, now)
            }
            RoomEvent::Unreadable => {
                session.receive_unreadable();
                Vec::new()
            }
            RoomEvent::Closed(reason) => {
                self.room = None;
                self.look = None;
                self.sharing.receive_close(reason, now);
                Vec::new()
            }
        }
    }
}

fn revision(text: &Shown) -> Revision {
    Revision::of(text.to_string().as_bytes())
}

/// What sync hears about the file of a live note.
enum Told {
    Role(LiveRole),
    /// See [`Step::Leave`].
    Left(Vec<ContentHash>),
}

fn role_of(role: FileRole) -> LiveRole {
    match role {
        FileRole::Leader => LiveRole::Leader,
        FileRole::Follower => LiveRole::Follower,
        FileRole::Waiting => LiveRole::Waiting,
    }
}

impl State {
    fn joined(&mut self) -> Option<&mut Joined> {
        match &mut self.part {
            Part::Joined(joined) => Some(joined),
            Part::Apart | Part::Asking { .. } => None,
        }
    }

    fn remember_file(&mut self) {
        let file = revision(&self.note.shown());
        if self.files.back() == Some(&file) {
            return;
        }
        self.files.push_back(file);
        if self.files.len() > KNOWN_FILES {
            self.files.pop_front();
        }
    }

    /// Hands what changed in the view to the others.
    fn tell_others(&mut self, now: Instant) {
        let text = self.note.shown();
        if text.typed_version != self.shown.typed_version {
            self.last_key = Some(now);
        }
        let Part::Joined(joined) = &mut self.part else {
            self.shown = text;
            return;
        };
        let edits = self.note.changes_since(&self.shown).into_iter();
        let edits = edits.map(|(range, text)| Edit { range, text }).collect();
        self.shown = text;
        // The server may have taken the right to write away before the app knows it.
        if !joined.sharing.session.edit_all(edits, now) {
            self.give_up(now);
        }
    }

    fn tell_cursor(&mut self, now: Instant) {
        let Some(cursor) = self.note.cursor() else {
            return;
        };
        if let Some(joined) = self.joined() {
            let selection = Selection {
                anchor: cursor.anchor,
                head: cursor.head,
            };
            joined.sharing.session.select(Some(selection), now);
        }
    }

    /// What changes the text or depends on it stays in the order in which it came.
    fn hear(&mut self, heard: Heard, now: Instant) {
        match heard {
            Heard::SyncChanged => self.follow_sync(now),
            Heard::Begun(number, files) => self.join(number, files, now),
            Heard::Opened(door, room) => {
                if let Some(joined) = self.joined().filter(|joined| joined.door == door) {
                    joined.room = room;
                    joined.has_opened = true;
                }
            }
            Heard::ServerAsked(number, has_answered) => {
                self.hear_others(now);
                let Some(joined) = self.joined().filter(|it| it.question == Some(number)) else {
                    return;
                };
                joined.question = None;
                if joined.sharing.hear_whether_it_answers(has_answered) {
                    self.give_up(now);
                }
            }
            Heard::ReachAsked { file, answer } => self.tell_whether_reached(file, answer, now),
            Heard::Weighed(number, _) => {
                let Some(joined) = self.joined() else {
                    return;
                };
                // It is here, so the time for it does not run out any more.
                let weighing = joined.weighing.as_mut().filter(|it| it.number == number);
                if let Some(weighing) = weighing {
                    weighing.until = now + LONGEST_HOLD + LONGEST_SEARCH;
                    self.hold(heard, now);
                }
            }
            Heard::FromRoom(..) | Heard::FileLookedAt(..) => {
                if self.joined().is_some() {
                    self.hold(heard, now);
                }
            }
        }
    }

    fn hold(&mut self, heard: Heard, now: Instant) {
        self.held.push_back(heard);
        self.held_since.get_or_insert(now);
    }

    /// When the text may change under the hands of the person, for what waits. Nothing waits for that
    /// once the connection ended.
    fn opens_at(&self, is_composing: bool) -> Option<Instant> {
        let since = self.held_since?;
        let Part::Joined(joined) = &self.part else {
            return None;
        };
        if !joined.has_opened {
            return None;
        }
        let has_ended = (self.held.iter())
            .any(|heard| matches!(heard, Heard::FromRoom(_, RoomEvent::Closed(_))));
        let Some(last_key) = self.last_key.filter(|_| !has_ended) else {
            return Some(since);
        };
        let pause = if is_composing {
            COMPOSING_PAUSE
        } else {
            TYPING_PAUSE
        };
        Some((last_key + pause).min(since + LONGEST_HOLD))
    }

    /// Takes everything that waited.
    fn hear_others(&mut self, now: Instant) {
        self.held_since = None;
        while let Some(heard) = self.held.pop_front() {
            let own = self.shown.clone();
            let Some(joined) = self.joined() else {
                self.held.clear();
                return;
            };
            let edits = match heard {
                Heard::FromRoom(door, event) if door == joined.door => joined.hear_room(event, now),
                Heard::Weighed(number, is_newer) => {
                    let asked = joined.weighing.take_if(|asked| asked.number == number);
                    asked.map_or_else(Vec::new, |asked| {
                        let session = &mut joined.sharing.session;
                        session.weigh(&asked.shared, is_newer, now)
                    })
                }
                Heard::FileLookedAt(number, has_left) => {
                    if joined.look.take_if(|look| *look == number).is_none() {
                        continue;
                    }
                    joined.sharing.hear_whether_file_left(has_left);
                    if has_left {
                        self.leave(now);
                        return;
                    }
                    Vec::new()
                }
                _ => continue,
            };
            if let Err(problem) = self.show(edits) {
                log::error!("a live note does not follow the others: {problem}");
                return self.give_up(now);
            }
            self.act(&own, now);
        }
    }

    fn show(&mut self, edits: Vec<Edit>) -> Result<(), String> {
        let Part::Joined(joined) = &self.part else {
            return Ok(());
        };
        let text = joined.sharing.session.text();
        if !edits.is_empty() {
            let edits = edits.into_iter().map(|edit| (edit.range, edit.text));
            let update = self.note.receive(edits.collect(), text);
            self.updates
                .push(update.map_err(|error| error.to_string())?);
            self.shown = self.note.shown();
        }
        match self.shown.len() {
            length if length == text.len() => Ok(()),
            length => Err(format!("{length} bytes here and {} there", text.len())),
        }
    }

    fn work(&mut self, now: Instant) {
        let own = self.shown.clone();
        let Some(joined) = self.joined() else {
            return;
        };
        joined.sharing.session.advance(now);
        let late = joined.weighing.take_if(|asked| asked.until <= now);
        if let Some(asked) = late {
            let edits = joined.sharing.session.weigh(&asked.shared, false, now);
            if let Err(problem) = self.show(edits) {
                log::error!("a live note does not follow the others: {problem}");
                return self.give_up(now);
            }
        }
        self.act(&own, now);
    }

    /// Does what is due. `own` is the text from before the last thing that the others did.
    fn act(&mut self, own: &Shown, now: Instant) {
        while let Some(joined) = self.joined() {
            let Some(step) = joined.sharing.next_step(now) else {
                break;
            };
            match step {
                Step::Open => self.open_room(),
                Step::Send { op, payload } => {
                    if let Some(room) = &joined.room {
                        room.send(op, payload);
                    }
                }
                Step::Compact { state, up_to } => {
                    if let Some(room) = &joined.room {
                        room.compact(state, up_to);
                    }
                }
                Step::Close => joined.room = None,
                Step::LeaveStamps(leaves_stamps) => joined.leaves_stamps = leaves_stamps,
                Step::Role(role) => self.ask_for_file(Told::Role(role_of(role))),
                Step::Leave(held) => self.ask_for_file(Told::Left(held)),
                // The other case is an older state that the server still had.
                Step::KeepCopy(text) => self.keep_copy(&text, text == own.to_string()),
                Step::Adopt(shared) => {
                    let path = self.inbox.path.clone();
                    self.sync.ask(move |engine, _| {
                        if let Err(error) = engine.adopt_shared(&path, &shared) {
                            log::error!("{path:?} is not merged with the shared text: {error}");
                        }
                    });
                }
                Step::Missed(lines) => {
                    let path = self.inbox.path.clone();
                    self.sync
                        .ask(move |engine, _| engine.hear_missed(&path, &lines));
                }
                Step::Weigh(shared) => self.weigh(shared, now),
                Step::Report(problem) => log::warn!("a live note: {problem}"),
                Step::AskServer => self.ask_server(),
                Step::LookAtFile(shared) => self.look_at_file(shared),
                Step::GiveUp => return self.give_up(now),
            }
        }
        if let Some(joined) = self.joined()
            && joined.sharing.session.status() == Status::Live
        {
            self.attempts.succeed();
        }
    }

    /// The text goes before the view hears of it, because what the file had is gone after the save.
    fn keep_copy(&mut self, text: &str, is_own: bool) {
        let note = &self.inbox.note;
        match (self.vault).keep_version(note, text, VersionReason::External) {
            Ok(()) => self.has_set_text_aside |= is_own,
            Err(error) => {
                log::error!("a text of {note:?} was not kept: {error}");
                if is_own {
                    self.unkept_texts.push(text.to_owned());
                }
            }
        }
    }

    fn weigh(&mut self, shared: String, now: Instant) {
        let number = self.inbox.number();
        let answer = Answer::new(&self.inbox, Heard::Weighed(number, false));
        let (path, text) = (self.inbox.path.clone(), shared.clone());
        self.sync.ask(move |engine, _| {
            let is_newer = engine.is_file_newer_than_shared(&path, &text);
            let is_newer = is_newer.unwrap_or_else(|error| {
                log::warn!("the versions of {path:?} do not tell which text is newer: {error}");
                false
            });
            answer.give(Heard::Weighed(number, is_newer));
        });
        if let Some(joined) = self.joined() {
            joined.weighing = Some(Weighing {
                number,
                shared,
                until: now + LONGEST_SEARCH,
            });
        }
    }

    fn look_at_file(&mut self, shared: String) {
        let number = self.inbox.number();
        let answer = Answer::new(&self.inbox, Heard::FileLookedAt(number, false));
        let path = self.inbox.path.clone();
        self.sync.ask(move |engine, _| {
            let has_left = engine.has_left_shared(&path, &shared);
            let has_left = has_left.unwrap_or_else(|error| {
                log::warn!("{path:?} was not compared with the shared text: {error}");
                false
            });
            answer.give(Heard::FileLookedAt(number, has_left));
        });
        if let Some(joined) = self.joined() {
            joined.look = Some(number);
        }
    }

    fn ask_server(&mut self) {
        let number = self.inbox.number();
        let answer = Answer::new(&self.inbox, Heard::ServerAsked(number, false));
        let path = self.inbox.path.clone();
        let Some(joined) = self.joined() else {
            return;
        };
        joined.question = Some(number);
        let files = joined.files.clone();
        in_background(move || {
            let has_answered = !matches!(files.info(&path), Err(error) if error.is_temporary());
            answer.give(Heard::ServerAsked(number, has_answered));
        });
    }

    fn open_room(&mut self) {
        let door = self.inbox.number();
        self.inbox.door.store(door, Ordering::Relaxed);
        let (inbox, sync) = (Arc::downgrade(&self.inbox), Arc::downgrade(&self.sync));
        let closed = Answer::new(
            &self.inbox,
            Heard::FromRoom(door, RoomEvent::Closed(CloseReason::Network)),
        );
        let opened = Answer::new(&self.inbox, Heard::Opened(door, None));
        let path = self.inbox.path.clone();
        let Some(joined) = self.joined() else {
            return;
        };
        joined.door = door;
        joined.has_opened = false;
        joined.room = None;
        let (files, is_known) = (joined.files.clone(), joined.sharing.session.is_ready());
        in_background(move || {
            if !wait_for_names(&sync, &inbox, door) || (is_known && is_gone(&files, &path)) {
                return;
            }
            let room = files.join_room(&path, move |event| {
                if let Some(inbox) = inbox.upgrade() {
                    inbox.tell(Heard::FromRoom(door, event));
                }
            });
            match room {
                Ok(room) => {
                    opened.give(Heard::Opened(door, Some(room)));
                    closed.take_back();
                }
                Err(error) => log::warn!("no thread for a live note: {error}"),
            }
        });
    }

    /// Ends the sharing here. The text stays, and the note syncs as a file.
    fn leave(&mut self, now: Instant) {
        let own = self.shown.clone();
        let Some(joined) = self.joined() else {
            return;
        };
        joined.sharing.session.close();
        self.act(&own, now);
        self.part = Part::Apart;
        self.inbox.door.store(0, Ordering::Relaxed);
        self.held.clear();
        self.held_since = None;
    }

    fn give_up(&mut self, now: Instant) {
        let Some(joined) = self.joined() else {
            return;
        };
        let last = joined.sharing.session.status();
        self.leave(now);
        let is_online = self.sync.connection() == Connection::Online;
        self.retry_at = Some(now + self.attempts.give_up(last, is_online));
    }

    fn follow_sync(&mut self, now: Instant) {
        let connection = self.sync.connection();
        if connection == Connection::Off {
            self.attempts.forget_refusal();
            self.hear_others(now);
            self.leave(now);
        }
        let is_online = connection == Connection::Online;
        if is_online && !self.was_online {
            self.attempts.start_over();
            self.retry_at = None;
            if let Some(joined) = self.joined() {
                joined.sharing.session.hurry(now);
            }
        }
        self.was_online = is_online;
        self.wants_to_join = true;
    }

    /// Only a note whose text is exactly the one on the server can begin. Sync leaves the file alone
    /// from that moment on.
    fn try_to_join(&mut self, now: Instant) {
        if self.retry_at.is_some_and(|at| at <= now) {
            self.retry_at = None;
            self.wants_to_join = true;
        }
        let can_ask =
            matches!(self.part, Part::Apart) && self.retry_at.is_none() && self.roles.is_empty();
        if !can_ask || !mem::take(&mut self.wants_to_join) {
            return;
        }
        if self.sync.connection() != Connection::Online
            || self.sync.has_unsaved(&self.inbox.note)
            || !self.inbox.note.is_markdown()
            || self.shown.len() > MAX_NOTE_BYTES
        {
            return;
        }
        let number = self.inbox.number();
        let answer = Answer::new(&self.inbox, Heard::Begun(number, None));
        let content = ContentHash::of(self.shown.to_string().as_bytes());
        let path = self.inbox.path.clone();
        self.sync.ask(move |engine, files| {
            if engine.settled_content(&path) != Some(content) {
                return;
            }
            match engine.capabilities() {
                Ok(server) if server.collab => {}
                Ok(_) => return,
                Err(error) => {
                    log::warn!("the server does not say whether notes can be live: {error}");
                    return;
                }
            }
            match engine.set_live_role(&path, Some(EngineRole::Waiting)) {
                Ok(()) if answer.give(Heard::Begun(number, Some(files.clone()))) => {}
                Ok(()) => {
                    if let Err(error) = engine.set_live_role(&path, None) {
                        log::error!("{path:?} is still held as shared: {error}");
                    }
                }
                Err(error) => log::error!("{path:?} is not shared live: {error}"),
            }
        });
        self.part = Part::Asking {
            number,
            known: self.shown.clone(),
        };
    }

    fn join(&mut self, number: u32, files: Option<VaultFiles>, now: Instant) {
        let known = match &self.part {
            Part::Asking {
                number: asked,
                known,
            } if *asked == number => known.to_string(),
            _ => return,
        };
        self.part = Part::Apart;
        let Some(files) = files else {
            return;
        };
        if self.sync.connection() == Connection::Off {
            return self.sync.set_role(self.inbox.path.clone(), None);
        }
        self.sync
            .set_role(self.inbox.path.clone(), Some(LiveRole::Waiting));
        let local = LocalNote {
            text: self.shown.to_string(),
            known,
            is_current: true,
        };
        self.part = Part::Joined(Box::new(Joined {
            sharing: Sharing::new(Session::new(local, self.me.clone(), now)),
            files,
            door: 0,
            has_opened: false,
            room: None,
            leaves_stamps: true,
            question: None,
            look: None,
            weighing: None,
        }));
    }

    /// Sync hears it once the file has the text of now.
    fn ask_for_file(&mut self, told: Told) {
        self.roles.push_back((self.inbox.number(), told));
        self.has_told_roles = false;
    }

    fn tell_roles(&mut self, number: u32) {
        while let Some((_, told)) = self.roles.pop_front_if(|(asked, _)| *asked <= number) {
            let path = self.inbox.path.clone();
            match told {
                Told::Role(role) => self.sync.set_role(path, Some(role)),
                Told::Left(held) => {
                    let left = path.clone();
                    self.sync
                        .ask(move |engine, _| engine.hear_held(&left, held));
                    self.sync.set_role(path, None);
                }
            }
        }
    }

    /// Answers once the server took everything that the file has. The file and the text of the view
    /// can differ, but nothing is in the file that was not in the text before.
    fn tell_whether_reached(&mut self, file: Revision, answer: mpsc::Sender<()>, now: Instant) {
        let is_settled = self.joined().is_some_and(|it| it.sharing.is_settled());
        if !is_settled || !self.files.contains(&file) {
            return;
        }
        let is_known = self.reached.lock().has(&file, SystemTime::now());
        let reached = Arc::clone(&self.reached);
        let tell = move || {
            if answer.send(()).is_err() {
                log::debug!("sync no longer waits for the others in a note");
            }
        };
        if is_known {
            return tell();
        }
        if let Some(joined) = self.joined() {
            joined.sharing.session.send_now();
        }
        let own = self.shown.clone();
        self.act(&own, now);
        if let Some(room) = self.joined().and_then(|joined| joined.room.as_ref()) {
            room.ask(move || {
                reached.lock().hear(file, SystemTime::now());
                tell();
            });
        }
    }

    fn end_turn(&mut self, is_composing: bool, now: Instant) -> LiveTurn {
        let people = self.people(now);
        let saves_for = (self.roles.back())
            .filter(|_| !mem::replace(&mut self.has_told_roles, true))
            .map(|(number, _)| *number);
        let sharing = match &self.part {
            Part::Joined(joined) => {
                let weighing = joined.weighing.as_ref().map(|asked| asked.until);
                joined
                    .sharing
                    .deadline(now)
                    .into_iter()
                    .chain(weighing)
                    .min()
            }
            Part::Apart | Part::Asking { .. } => None,
        };
        let named = self.places.moved.values().map(|(_, at)| *at + NAMED_FOR);
        let due = (sharing.into_iter())
            .chain(self.opens_at(is_composing))
            .chain(self.retry_at)
            .chain(named.filter(|until| *until > now))
            .min();
        LiveTurn {
            updates: mem::take(&mut self.updates),
            people,
            wait: due.map(|due| due.saturating_duration_since(now).as_millis() as u32 + 1),
            saves_for,
            has_set_text_aside: mem::take(&mut self.has_set_text_aside),
            unkept_texts: mem::take(&mut self.unkept_texts),
        }
    }

    fn people(&mut self, now: Instant) -> Vec<LivePerson> {
        let people = match &self.part {
            Part::Joined(joined) => joined.sharing.session.people(),
            Part::Apart | Part::Asking { .. } => Vec::new(),
        };
        let places = &mut self.places;
        if people.is_empty() {
            places.moved.clear();
            places.text = self.shown.clone();
            return Vec::new();
        }
        // What is written before a cursor moves it without the person.
        let changes = self.note.changes_since(&places.text);
        places.text = self.shown.clone();
        let moved = &mut places.moved;
        moved.retain(|id, _| people.iter().any(|person| person.peer.client_id == *id));
        let shown = people.into_iter().filter_map(|person| {
            let selection = person.selection?;
            let id = person.peer.client_id;
            let (last, at) = moved.entry(id).or_insert((selection, now));
            let follows = Selection {
                anchor: follow(&changes, last.anchor),
                head: follow(&changes, last.head),
            };
            if follows != selection {
                *at = now;
            }
            *last = selection;
            Some(LivePerson {
                name: person.peer.display_name,
                color: 0xff00_0000 | person.color.0,
                anchor: self.shown.units(selection.anchor),
                head: self.shown.units(selection.head),
                is_named: now < *at + NAMED_FOR,
            })
        });
        shown.collect()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use sync::{Access, AccessLevel, VaultId};

    use super::*;
    use crate::{
        NoteEdit, NoteLook, NoteRange,
        test_phone::{EMAIL, Phone, VAULT, server, two_phones_at, wait_until},
    };

    const NOTE: &str = "note.md";
    const START: &str = "---\ntags: []\n---\none\n";

    #[derive(Default)]
    struct Wakes(AtomicBool);

    impl LiveNoteListener for Wakes {
        fn wake(&self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    /// The view of a note, and the app that saves it.
    struct Screen<'a> {
        phone: &'a Phone,
        note: Arc<OpenNote>,
        live: LiveNote,
        shown: Mutex<String>,
        people: Mutex<Vec<LivePerson>>,
        has_set_text_aside: AtomicBool,
    }

    impl<'a> Screen<'a> {
        fn open(phone: &'a Phone) -> Self {
            let text = phone.text(NOTE).unwrap();
            let look = Arc::new(NoteLook::new("{}", None, false, false, "[]"));
            let note = Arc::new(OpenNote::new(&text, look).unwrap());
            let (id, name) = ("me".to_owned(), "Ada".to_owned());
            let wakes = Arc::new(Wakes::default());
            let live = (phone.vault).share_note(NOTE, note.clone(), id, name, wakes);
            Self {
                phone,
                shown: Mutex::new(note.text().text),
                live: live.unwrap(),
                note,
                people: Mutex::default(),
                has_set_text_aside: AtomicBool::new(false),
            }
        }

        fn turn(&self, is_last: bool) {
            let turn = self.live.turn(false, is_last);
            for update in &turn.updates {
                let mut shown = self.shown.lock();
                for edit in update.edits.iter().rev() {
                    let start = edit.start as usize;
                    shown.replace_range(start..start + edit.length as usize, &edit.text);
                }
            }
            *self.people.lock() = turn.people;
            (self.has_set_text_aside).fetch_or(turn.has_set_text_aside, Ordering::Relaxed);
            if let Some(number) = turn.saves_for {
                self.save();
                self.live.note_is_saved(number);
            }
            assert_eq!(*self.shown.lock(), self.note.text().text);
        }

        fn save(&self) {
            let text = self.note.text();
            if self.live.is_being_saved().may_write {
                self.phone.write(NOTE, &(text.front + &text.text));
            }
        }

        fn type_at(&self, start: usize, text: &str) {
            self.shown.lock().insert_str(start, text);
            let edit = NoteEdit {
                start: start as u32,
                length: 0,
                text: text.to_owned(),
            };
            self.note.edit(edit, true).unwrap();
            let length = 0;
            let start = (start + text.len()) as u32;
            self.note.select(Some(NoteRange { start, length }));
            self.turn(false);
        }

        fn shows(&self, text: &str) -> bool {
            self.turn(false);
            *self.shown.lock() == text
        }

        fn is_together(&self) -> bool {
            self.turn(false);
            let state = self.live.state.lock();
            matches!(&state.part, Part::Joined(joined)
                if joined.sharing.is_settled() && !joined.sharing.session.is_alone())
        }
    }

    fn together<'a>([ada, bob]: &'a [Phone; 2]) -> [Screen<'a>; 2] {
        ada.write(NOTE, START);
        ada.start(None);
        bob.start(None);
        wait_until("both have the note", || {
            let has_settled = |phone: &Phone| phone.status()["phase"] == "upToDate";
            bob.text(NOTE).is_some() && has_settled(ada) && has_settled(bob)
        });
        let screens = [ada, bob].map(Screen::open);
        wait_until("both are in the note", || {
            let [ada, bob] = screens.each_ref().map(Screen::is_together);
            ada && bob
        });
        screens
    }

    fn newest(phone: &Phone) -> String {
        let versions = phone.vault.synced_versions(NOTE).unwrap();
        let newest = versions.iter().map(|sent| sent.version).max().unwrap();
        phone.vault.read_synced_version(NOTE, newest).unwrap()
    }

    #[test]
    fn two_phones_write_in_a_note_at_once() {
        let server = server();
        let socket = server.listen().unwrap();
        let phones = two_phones_at(&server, &socket.url);
        let [ada, bob] = &together(&phones);

        ada.type_at(4, "two\n");
        wait_until("bob sees it", || {
            ada.turn(false);
            bob.shows("one\ntwo\n")
        });
        wait_until("bob sees where ada is", || {
            ada.turn(false);
            bob.turn(false);
            let people = bob.people.lock();
            people
                .first()
                .is_some_and(|ada| (ada.anchor, ada.head) == (8, 8))
        });

        bob.type_at(0, "a");
        ada.type_at(0, "b");
        thread::sleep(TYPING_PAUSE / 10);
        ada.turn(true);
        thread::sleep(TYPING_PAUSE / 10);
        bob.type_at(1, "c");
        assert!(!bob.shown.lock().contains('b'), "it came while bob typed");
        wait_until("it comes at the end", || {
            ada.turn(false);
            bob.turn(true);
            bob.shown.lock().contains('b')
        });

        let text = format!("---\ntags: [a]\n---\n{}", ada.shown.lock());
        ada.note.reload(&text, ada.note.text().version).unwrap();
        ada.live.has_file();
        wait_until("both have the same text and properties", || {
            ada.turn(false);
            bob.turn(false);
            let (ada, bob) = (ada.note.text(), bob.note.text());
            (ada.front, ada.text) == (bob.front, bob.text)
        });
        assert_eq!(bob.note.text().front, "---\ntags: [a]\n---\n");
        let text = ada.note.text();
        let whole = text.front + &text.text;
        for screen in [ada, bob] {
            screen.save();
        }
        wait_until("one of them sends the file", || {
            ada.turn(false);
            bob.turn(false);
            newest(&phones[0]) == whole
        });

        let path: SyncPath = NOTE.parse().unwrap();
        let sent = ContentHash::of(whole.as_bytes());
        wait_until("the sync of both knows that file", || {
            ada.turn(false);
            bob.turn(false);
            phones.iter().all(|phone| {
                let (answer, answered) = mpsc::channel();
                let path = path.clone();
                phone.vault.sync.ask(move |engine, _| {
                    answer.send(engine.settled_content(&path)).ok();
                });
                answered.recv().unwrap() == Some(sent)
            })
        });

        ada.live.stop_sharing();
        let keeps_the_file = || {
            bob.turn(false);
            phones[1].vault.sync.live.lock().get(&path) == Some(&LiveRole::Leader)
        };
        wait_until("bob keeps the file", keeps_the_file);
        bob.type_at(0, "d");
        bob.save();
        wait_until("bob sends the file", || {
            bob.turn(false);
            newest(&phones[1]).ends_with(&*bob.shown.lock())
        });
    }

    #[test]
    fn what_cannot_be_written_any_more_goes_to_the_history() {
        let server = server();
        let socket = server.listen().unwrap();
        let phones = two_phones_at(&server, &socket.url);
        let [ada, bob] = &together(&phones);
        let access = Access::Limited {
            base: AccessLevel::View,
            rules: Vec::new(),
        };
        socket.close_rooms(EMAIL, 1012);
        wait_until("ada is alone", || {
            ada.turn(false);
            let mut state = ada.live.state.lock();
            (state.joined()).is_some_and(|joined| !joined.sharing.is_settled())
        });
        socket.hang_rooms(true);
        ada.type_at(4, "mine\n");
        server.set_access(&VaultId::new(VAULT.to_owned()), EMAIL, access);
        socket.hang_rooms(false);
        wait_until("ada shows the text of everyone again", || {
            bob.turn(false);
            ada.shows("one\n")
        });
        assert!(ada.has_set_text_aside.load(Ordering::Relaxed));
        let versions = phones[0].vault.versions(NOTE).unwrap();
        let mut texts = versions
            .iter()
            .map(|version| phones[0].vault.read_version(NOTE, &version.id).unwrap());
        assert!(texts.any(|text| text.contains("mine")));
    }
}
