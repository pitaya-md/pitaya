use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use async_channel::{Receiver, Sender};
use collab::{Action, Edit, FileRole, LocalNote, MAX_NOTE_BYTES, Me, Person, Session, Status};
use editor::{BufferEvent, ChangeSet, Snapshot};
use futures::{FutureExt, select_biased};
use gpui::{App, AppContext, Context, Entity, EntityId, Global, Subscription, Task, WeakEntity};
use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet};
use sync::{
    ContentHash, SyncPath,
    collab::{CloseReason, ServerFrame},
};
use sync_client::{Room, RoomEvent, VaultFiles};
use sync_engine::LiveRole;
use sync_ui::{ReachAsked, SyncAccount, VaultSync, VersionKept};
use vault::{Revision, Vault, VersionReason};
use workspace::{Document, OpenVault, Problem};

/// How long the others can be out of reach before the note syncs as a file again, when the server
/// answers all the same.
const LONGEST_ABSENCE: Duration = Duration::from_secs(30);
/// Nobody needs to hear of a shorter one.
const SHORT_ABSENCE: Duration = Duration::from_secs(3);
const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(10 * 60);
/// How often the server has to refuse a connection while it answers. A single time can be the moment
/// in which it comes back.
const REFUSALS: u32 = 2;
/// When another note may give its connection back soon.
const FIRST_TURN: Duration = Duration::from_secs(10);
const LAST_TURN: Duration = Duration::from_secs(60);
/// How long a note keeps its connection after it went out of sight. The server gives each person
/// only a few.
const OUT_OF_SIGHT: Duration = Duration::from_secs(10);
/// How long an answer of the server counts. Sync asks again after a while when it comes late.
const ANSWER_COUNTS: Duration = Duration::from_secs(10);
const RENAME_PAUSE: Duration = Duration::from_secs(1);
/// How long sync has to find the shared text among the versions of the file. It may be in the middle
/// of a long round.
const LONGEST_SEARCH: Duration = Duration::from_secs(5);

#[derive(Default)]
struct LiveNotes(FxHashMap<EntityId, WeakEntity<LiveNote>>);

impl Global for LiveNotes {}

/// How a note stands with the others who have it open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Nobody else can be there, such as without sync.
    Alone,
    Connecting,
    Together,
    /// The connection went away a moment ago. What the person writes waits here.
    Reconnecting,
    /// The server offers it, but there is no connection. The note syncs as a file.
    OutOfReach,
    /// The person has as many live notes as the server allows. The note syncs as a file.
    TooMany,
}

/// An open note, while others may edit it too. All views of the note share one.
pub struct LiveNote {
    vault: Vault,
    document: WeakEntity<Document>,
    sync: Entity<VaultSync>,
    state: State,
    /// Why there is no connection, although the server offers it.
    refused: Option<Standing>,
    failures: u32,
    retry: Option<Task<()>>,
    /// Runs while the file is gone and may come back under another name.
    missing: Option<Task<()>>,
    was_online: bool,
    /// The views that show the note.
    seen_in: FxHashSet<EntityId>,
    is_hidden: bool,
    hiding: Option<Task<()>>,
    _subscriptions: [Subscription; 4],
}

enum State {
    Apart,
    Asking,
    Joined(Box<Joined>),
}

struct Joined {
    session: Session,
    room: Option<Room>,
    files: VaultFiles,
    /// Follows the name of the note, also for a role that is still on its way.
    path: Rc<RefCell<SyncPath>>,
    /// The text that the session and the editor both have.
    text: Snapshot,
    /// Each with the name under which the others were met.
    roles: Sender<(SyncPath, Option<LiveRole>)>,
    absent_since: Option<Instant>,
    refusals: u32,
    question: Option<Task<()>>,
    /// What everyone had when the connection ended, until it is clear that the file still has it.
    away_from: Option<String>,
    /// The role that sync hears of after that.
    held_role: Option<LiveRole>,
    look: Option<Task<()>>,
    weighing: Option<Task<()>>,
    /// What the file had when the server last said that everything reached it. The clock goes on while
    /// the computer sleeps.
    reached: Arc<Mutex<Option<(Revision, SystemTime)>>>,
    hearing: Task<()>,
    timer: Task<()>,
}

impl LiveNote {
    pub fn of(open: &Entity<OpenVault>, document: &Entity<Document>, cx: &mut App) -> Entity<Self> {
        let id = document.entity_id();
        if let Some(note) = Self::known(document, cx) {
            return note;
        }
        let vault = open.read(cx).vault().clone();
        let sync = VaultSync::of(open, cx);
        let note = cx.new(|cx| Self::new(vault, document, sync, cx));
        let notes = &mut cx.default_global::<LiveNotes>().0;
        notes.insert(id, note.downgrade());
        cx.observe_release(&note, move |note, cx| {
            if let State::Joined(joined) = &mut note.state {
                joined.leave();
            }
            let notes = &mut cx.default_global::<LiveNotes>().0;
            if notes.get(&id).is_some_and(|note| !note.is_upgradable()) {
                notes.remove(&id);
            }
        })
        .detach();
        note
    }

    pub fn known(document: &Entity<Document>, cx: &App) -> Option<Entity<Self>> {
        let notes = &cx.try_global::<LiveNotes>()?.0;
        notes.get(&document.entity_id())?.upgrade()
    }

    fn new(
        vault: Vault,
        document: &Entity<Document>,
        sync: Entity<VaultSync>,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = document.read(cx).buffer().clone();
        let mut this = Self {
            _subscriptions: [
                cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| this.turn(cx)),
                cx.observe(document, |this, _, cx| this.follow_document(cx)),
                cx.observe(&sync, |this, _, cx| this.follow_sync(cx)),
                cx.subscribe(&sync, |this, _, asked: &ReachAsked, cx| {
                    this.tell_whether_reached(asked, cx);
                }),
            ],
            vault,
            document: document.downgrade(),
            was_online: sync.read(cx).is_online(),
            sync,
            state: State::Apart,
            refused: None,
            failures: 0,
            retry: None,
            missing: None,
            seen_in: FxHashSet::default(),
            is_hidden: false,
            hiding: None,
        };
        this.try_to_join(cx);
        this
    }

    pub fn standing(&self, cx: &App) -> Standing {
        match &self.state {
            State::Joined(joined) => {
                let now = cx.background_executor().now();
                match joined.absent_since {
                    Some(since) if since + SHORT_ABSENCE <= now => Standing::Reconnecting,
                    _ if joined.session.status() == Status::Live => Standing::Together,
                    _ => self.refused.unwrap_or(Standing::Connecting),
                }
            }
            // Without the server the state of sync says enough.
            State::Apart | State::Asking => self
                .refused
                .filter(|_| self.sync.read(cx).is_online())
                .unwrap_or(Standing::Alone),
        }
    }

    /// The others in the note. Their places are in the text of the editor.
    pub fn people(&self) -> Vec<Person> {
        match &self.state {
            State::Joined(joined) => joined.session.people(),
            State::Apart | State::Asking => Vec::new(),
        }
    }

    /// A note that nobody sees syncs as a file, and gives its connection to those that show.
    pub(crate) fn set_seen(&mut self, view: EntityId, is_seen: bool, cx: &mut Context<Self>) {
        if is_seen {
            self.seen_in.insert(view);
            let was_hiding = self.hiding.take().is_some();
            self.is_hidden = false;
            if was_hiding {
                // Another note may have given its connection back meanwhile.
                if self.refused == Some(Standing::TooMany) {
                    self.retry = None;
                    self.failures = 0;
                }
                self.try_to_join(cx);
            }
        } else if self.seen_in.remove(&view) && self.seen_in.is_empty() {
            self.hiding = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(OUT_OF_SIGHT).await;
                this.update(cx, |this, cx| {
                    this.is_hidden = true;
                    this.turn(cx);
                })
                .ok();
            }));
        }
    }

    /// Without a connection the note waits for it, because the others lack what was written here.
    fn rest(&mut self, cx: &mut Context<Self>) {
        if self.is_hidden
            && let State::Joined(joined) = &self.state
            && joined.session.status() == Status::Live
            && joined.away_from.is_none()
        {
            self.leave(cx);
        }
    }

    /// Shows the others where this person is.
    pub(crate) fn select(&mut self, selection: collab::Selection, cx: &mut Context<Self>) {
        self.turn(cx);
        let now = cx.background_executor().now();
        if let State::Joined(joined) = &mut self.state {
            joined.session.select(Some(selection), now);
            self.act(cx);
        }
    }

    fn follow_document(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.path(cx) else {
            // A file that is gone can have another name, and the app hears of that a moment later.
            // Whoever leaves and joins again would add the same words to the shared text once more.
            self.missing.get_or_insert_with(|| {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(RENAME_PAUSE).await;
                    this.update(cx, |this, cx| {
                        this.missing = None;
                        if this.path(cx).is_none() {
                            this.leave(cx);
                        }
                    })
                    .ok();
                })
            });
            return;
        };
        self.missing = None;
        if let State::Joined(joined) = &mut self.state
            && *joined.path.borrow() != path
        {
            // The server knows a connection by the name that the note had when it began.
            *joined.path.borrow_mut() = path;
            joined.room = None;
            joined.hearing = Task::ready(());
            let now = cx.background_executor().now();
            if joined.session.status() != Status::Closed {
                let reason = CloseReason::ServerShutdown;
                joined.session.receive_close(reason, now);
            }
            self.turn(cx);
        }
        self.try_to_join(cx);
    }

    fn follow_sync(&mut self, cx: &mut Context<Self>) {
        let sync = self.sync.read(cx);
        let (is_online, can_go_on) = (sync.is_online(), sync.is_running() && !sync.is_paused());
        if !can_go_on {
            self.refused = None;
            self.leave(cx);
        }
        if is_online && !self.was_online {
            self.failures = 0;
            self.retry = None;
            if let State::Joined(joined) = &mut self.state {
                joined.session.hurry(cx.background_executor().now());
            }
        }
        self.was_online = is_online;
        self.turn(cx);
        self.try_to_join(cx);
    }

    /// The note on the server. Nothing for one that is gone or cannot be shared.
    fn path(&self, cx: &App) -> Option<SyncPath> {
        let document = self.document.upgrade()?.read(cx);
        if matches!(document.problem(), Some(Problem::Deleted)) {
            return None;
        }
        let path = document.path();
        path.is_markdown().then(|| path.as_str().parse().ok())?
    }

    fn try_to_join(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state, State::Apart) || self.retry.is_some() || self.is_hidden {
            return;
        }
        let Some((path, document)) = self.path(cx).zip(self.document.upgrade()) else {
            return;
        };
        let sync = self.sync.read(cx);
        let Some(account) = sync.account().filter(|_| sync.is_online()).cloned() else {
            return;
        };
        account.update(cx, SyncAccount::load);
        let Some(account) = account.read(cx).signed_in().cloned() else {
            return;
        };
        let note = document.read(cx);
        let text = note.buffer().read(cx).snapshot();
        if note.is_unsaved(cx) || note.problem().is_some() || text.len() > MAX_NOTE_BYTES {
            return;
        }
        let me = Me {
            id: account.user_id,
            name: account.display_name.unwrap_or(account.email),
            avatar_url: None,
            syncs_files: true,
        };
        let content = ContentHash::of(text.to_string().as_bytes());
        let begun = self.sync.read(cx).begin_live(path.clone(), content, cx);
        let sync = self.sync.clone();
        self.state = State::Asking;
        cx.spawn(async move |this, cx| {
            let files = begun.await;
            let has_begun = files.is_some();
            let is_taken = this.update(cx, |this, cx| {
                this.state = State::Apart;
                match files {
                    Some(files) => this.join(path.clone(), files, text, me, cx),
                    None => false,
                }
            });
            if has_begun && !is_taken.unwrap_or_default() {
                let ended = sync.read_with(cx, |sync, cx| sync.set_live_role(path, None, cx));
                ended.await;
            }
        })
        .detach();
    }

    /// `known` is the text of the note on the server.
    fn join(
        &mut self,
        path: SyncPath,
        files: VaultFiles,
        known: Snapshot,
        me: Me,
        cx: &mut Context<Self>,
    ) -> bool {
        let sync = self.sync.read(cx);
        let can_begin =
            sync.is_running() && !sync.is_paused() && self.path(cx) == Some(path.clone());
        let Some(document) = self.document.upgrade().filter(|_| can_begin) else {
            return false;
        };
        document.update(cx, |document, _| document.leave_stamps(true));
        let text = document.read(cx).buffer().read(cx).snapshot();
        let local = LocalNote {
            text: text.to_string(),
            known: known.to_string(),
            is_current: true,
        };
        let path = Rc::new(RefCell::new(path));
        let (roles, new_roles) = async_channel::unbounded();
        let document = document.downgrade();
        cx.spawn({
            let sync = self.sync.clone();
            async move |_, cx| keep_roles(new_roles, &document, &sync, cx).await
        })
        .detach();
        self.state = State::Joined(Box::new(Joined {
            session: Session::new(local, me, cx.background_executor().now()),
            room: None,
            files,
            path,
            text,
            roles,
            absent_since: None,
            refusals: 0,
            question: None,
            away_from: None,
            held_role: None,
            look: None,
            weighing: None,
            reached: Arc::default(),
            hearing: Task::ready(()),
            timer: Task::ready(()),
        }));
        self.act(cx);
        true
    }

    /// Ends the sharing here. The text stays, and the note syncs as a file.
    fn leave(&mut self, cx: &mut Context<Self>) {
        if let State::Joined(joined) = &mut self.state {
            joined.session.close();
            self.act(cx);
            self.state = State::Apart;
            self.document
                .update(cx, |document, _| document.leave_stamps(false))
                .ok();
            cx.notify();
        }
    }

    fn give_up(&mut self, cx: &mut Context<Self>) {
        let is_one_too_many = matches!(&self.state, State::Joined(joined)
            if joined.session.status() == Status::Offline(CloseReason::TooMany));
        self.leave(cx);
        let (standing, first, last) = match is_one_too_many {
            true => (Standing::TooMany, FIRST_TURN, LAST_TURN),
            false => (Standing::OutOfReach, FIRST_RETRY, LAST_RETRY),
        };
        self.refused = self.sync.read(cx).is_online().then_some(standing);
        let wait = first * 2_u32.saturating_pow(self.failures);
        self.failures = (self.failures + 1).min(8);
        self.retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait.min(last)).await;
            this.update(cx, |this, cx| {
                this.retry = None;
                this.try_to_join(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    /// Hands what changed in the editor to the others, and does what is due.
    fn turn(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        let Some(document) = self.document.upgrade() else {
            return;
        };
        let buffer = document.read(cx).buffer().read(cx);
        let changes = buffer.changes_since(&joined.text);
        let edits = changes.edits().iter().map(|edit| Edit {
            range: edit.range.clone(),
            text: edit.text.to_string(),
        });
        let is_taken = joined.session.edit_all(edits.collect(), now);
        joined.text = buffer.snapshot();
        // The server may have taken the right to write away before the app knows it.
        if !is_taken {
            return self.give_up(cx);
        }
        joined.session.advance(now);
        self.act(cx);
        self.rest(cx);
    }

    /// Answers once the server took everything that the file has. The file and the text of the
    /// editor can differ, but nothing is in the file that was not in the text before.
    fn tell_whether_reached(&mut self, asked: &ReachAsked, cx: &mut Context<Self>) {
        let revision = self.document.read_with(cx, |document, _| {
            (*document.path() == asked.note).then(|| document.file_revision())
        });
        if revision.ok().flatten().flatten() != Some(asked.file) {
            return;
        }
        self.turn(cx);
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        if joined.session.status() != Status::Live || joined.away_from.is_some() {
            return;
        }
        let (file, answer) = (asked.file, asked.answer.clone());
        let is_known = joined.reached.lock().is_some_and(|(reached, at)| {
            reached == file && at.elapsed().is_ok_and(|passed| passed < ANSWER_COUNTS)
        });
        if !is_known {
            joined.session.send_now();
            self.act(cx);
        }
        let State::Joined(joined) = &self.state else {
            return;
        };
        let reached = joined.reached.clone();
        let tell = move || {
            if answer.send(()).is_err() {
                log::debug!("sync no longer waits for the others in a note");
            }
        };
        match &joined.room {
            _ if is_known => tell(),
            Some(room) => room.ask(move || {
                *reached.lock() = Some((file, SystemTime::now()));
                tell();
            }),
            None => {}
        }
    }

    fn hear(&mut self, event: RoomEvent, cx: &mut Context<Self>) {
        self.turn(cx);
        let now = cx.background_executor().now();
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        let session = &mut joined.session;
        let edits = match event {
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
                joined.room = None;
                joined.look = None;
                if session.status() == Status::Live && joined.away_from.is_none() {
                    joined.away_from = Some(session.text().to_owned());
                    session.hold_back();
                }
                session.receive_close(reason, now);
                self.ask_whether_refused(cx);
                Vec::new()
            }
        };
        self.follow_others(edits, cx);
    }

    fn follow_others(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) {
        let State::Joined(joined) = &self.state else {
            return;
        };
        let own = joined.text.clone();
        if let Err(problem) = self.show(edits, cx) {
            log::error!("a live note does not follow the others: {problem}");
            return self.give_up(cx);
        }
        self.act_after(&own, cx);
    }

    /// Asks sync whether the file on the server came after the shared text.
    fn weigh(
        joined: &Joined,
        shared: String,
        sync: &Entity<VaultSync>,
        cx: &Context<Self>,
    ) -> Task<()> {
        let path = joined.path.borrow().clone();
        let is_newer = sync
            .read(cx)
            .is_file_newer_than_shared(path, shared.clone(), cx);
        cx.spawn(async move |this, cx| {
            let mut limit = cx.background_executor().timer(LONGEST_SEARCH).fuse();
            let is_newer = select_biased! {
                is_newer = is_newer.fuse() => is_newer,
                () = limit => false,
            };
            this.update(cx, |this, cx| {
                this.turn(cx);
                let now = cx.background_executor().now();
                let State::Joined(joined) = &mut this.state else {
                    return;
                };
                let edits = joined.session.weigh(&shared, is_newer, now);
                this.follow_others(edits, cx);
            })
            .ok();
        })
    }

    /// While nothing reaches the server, the note waits: the others get its changes when it is back,
    /// and merging files would have to guess what everyone had. Only a server that answers and still
    /// gives no connection makes the note a file.
    fn ask_whether_refused(&mut self, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        let is_long = (joined.absent_since).is_some_and(|since| since + LONGEST_ABSENCE <= now);
        if !is_long || joined.question.is_some() {
            return;
        }
        let (files, path) = (joined.files.clone(), joined.path.borrow().clone());
        let answered = cx.background_spawn(async move {
            !matches!(files.info(&path), Err(error) if error.is_temporary())
        });
        joined.question = Some(cx.spawn(async move |this, cx| {
            let has_answered = answered.await;
            this.update(cx, |this, cx| {
                let State::Joined(joined) = &mut this.state else {
                    return;
                };
                joined.question = None;
                if !has_answered {
                    joined.refusals = 0;
                    return;
                }
                if joined.absent_since.is_none() {
                    return;
                }
                joined.refusals += 1;
                if joined.refusals >= REFUSALS {
                    this.give_up(cx);
                }
            })
            .ok();
        }));
    }

    /// Someone may have changed the file while nobody shared it, and that is not in the shared text.
    /// The note then becomes a file, which is merged from what everyone had. With others there it is
    /// in the shared text, because they began with the file.
    fn look_at_file(&mut self, cx: &mut Context<Self>) {
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        if joined.session.status() != Status::Live || joined.look.is_some() {
            return;
        }
        let Some(before) = &joined.away_from else {
            return;
        };
        if !joined.session.is_alone() {
            joined.away_from = None;
            joined.release_role();
            return;
        }
        let shared = joined.session.met().unwrap_or(before).to_owned();
        let path = joined.path.borrow().clone();
        let has_left = self.sync.read(cx).has_left_shared(path, shared, cx);
        joined.look = Some(cx.spawn(async move |this, cx| {
            let has_left = has_left.await;
            this.update(cx, |this, cx| {
                let State::Joined(joined) = &mut this.state else {
                    return;
                };
                joined.look = None;
                joined.away_from = None;
                if has_left {
                    this.leave(cx);
                } else {
                    joined.session.share();
                    joined.release_role();
                    this.turn(cx);
                }
            })
            .ok();
        }));
    }

    fn show(&mut self, edits: Vec<Edit>, cx: &mut Context<Self>) -> Result<(), String> {
        let (State::Joined(joined), Some(document)) = (&mut self.state, self.document.upgrade())
        else {
            return Ok(());
        };
        if !edits.is_empty() {
            let edits = edits.into_iter().map(|edit| (edit.range, edit.text));
            let changes = ChangeSet::new(&joined.text, edits).map_err(|error| error.to_string())?;
            document
                .update(cx, |document, cx| document.receive(changes, cx))
                .map_err(|error| error.to_string())?;
            joined.text = document.read(cx).buffer().read(cx).snapshot();
        }
        let expected = joined.session.text().len();
        match joined.text.len() {
            length if length == expected => Ok(()),
            length => Err(format!("{length} bytes here and {expected} there")),
        }
    }

    fn act(&mut self, cx: &mut Context<Self>) {
        if let State::Joined(joined) = &self.state {
            let own = joined.text.clone();
            self.act_after(&own, cx);
        }
    }

    /// `own` is the text from before the last thing that the others did.
    fn act_after(&mut self, own: &Snapshot, cx: &mut Context<Self>) {
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        while let Some(action) = joined.session.next_action() {
            match action {
                Action::Open => joined.hearing = Self::open_room(joined, &self.sync, cx),
                Action::Send { .. } | Action::Compact { .. } | Action::Close | Action::Role(_) => {
                    if let Action::Role(role) = action {
                        let is_free = matches!(role, None | Some(FileRole::Leader));
                        let document = &self.document;
                        document
                            .update(cx, |document, _| document.leave_stamps(!is_free))
                            .ok();
                    }
                    joined.carry_out(action);
                }
                Action::KeepCopy(text) => {
                    // The other case is an older state that the server still had.
                    let is_own = *own.to_string() == *text;
                    keep_copy(&self.vault, &self.document, &self.sync, text, is_own, cx);
                }
                Action::Adopt(shared) => {
                    let path = joined.path.borrow().clone();
                    (self.sync.read(cx)).adopt_shared(path, shared);
                }
                Action::Missed(lines) => {
                    let path = joined.path.borrow().clone();
                    self.sync.read(cx).hear_missed(path, lines);
                }
                Action::Weigh(shared) => {
                    joined.weighing = Some(Self::weigh(joined, shared, &self.sync, cx));
                }
                Action::Report(problem) => log::warn!("a live note: {problem}"),
            }
        }
        self.look_at_file(cx);
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        cx.notify();
        let now = cx.background_executor().now();
        match joined.session.status() {
            Status::Live => {
                joined.absent_since = None;
                joined.refusals = 0;
                self.refused = None;
                self.failures = 0;
            }
            Status::Offline(_) => {
                joined.absent_since.get_or_insert(now);
                if !joined.session.is_ready() {
                    return self.give_up(cx);
                }
            }
            Status::Unavailable(_) => return self.give_up(cx),
            Status::Connecting | Status::Closed => {}
        }
        let notice = joined.absent_since.map(|since| since + SHORT_ABSENCE);
        let notice = notice.filter(|notice| *notice > now);
        if let Some(due) = joined.session.deadline().into_iter().chain(notice).min() {
            joined.timer = cx.spawn(async move |this, cx| {
                let wait = due.saturating_duration_since(now);
                cx.background_executor().timer(wait).await;
                this.update(cx, Self::turn).ok();
            });
        }
    }

    fn open_room(joined: &Joined, sync: &Entity<VaultSync>, cx: &Context<Self>) -> Task<()> {
        let (say, heard) = async_channel::unbounded();
        let (files, path, sync) = (joined.files.clone(), joined.path.clone(), sync.clone());
        let is_known = joined.session.is_ready();
        cx.spawn(async move |this, cx| {
            // Under a name that the server does not have yet, nobody else would be there.
            while !sync.read_with(cx, |sync, cx| sync.knows_names(cx)).await {
                cx.background_executor().timer(RENAME_PAUSE).await;
            }
            let path = path.borrow().clone();
            // Someone may have moved the note or deleted it. Under its old name, the changes from here
            // would make another one.
            if is_known {
                let (files, path) = (files.clone(), path.clone());
                let there = cx.background_spawn(async move { files.info(&path) }).await;
                if there.is_ok_and(|there| there.is_none_or(|there| there.deleted)) {
                    let event = RoomEvent::Closed(CloseReason::Network);
                    this.update(cx, |this, cx| this.hear(event, cx)).ok();
                    return;
                }
            }
            let failed = say.clone();
            let room = files.join_room(&path, move |event| {
                if say.try_send(event).is_err() {
                    log::trace!("nobody listens to a live note any more");
                }
            });
            let taken = this.update(cx, |this, _| match (&mut this.state, room) {
                (State::Joined(joined), Ok(room)) => joined.room = Some(room),
                (_, Ok(_)) => {}
                (_, Err(error)) => {
                    log::warn!("no thread for a live note: {error}");
                    failed
                        .try_send(RoomEvent::Closed(CloseReason::Network))
                        .ok();
                }
            });
            drop(failed);
            if taken.is_err() {
                return;
            }
            while let Ok(event) = heard.recv().await {
                if this.update(cx, |this, cx| this.hear(event, cx)).is_err() {
                    return;
                }
            }
        })
    }
}

impl Joined {
    /// Says goodbye while the app forgets the note.
    fn leave(&mut self) {
        self.session.close();
        while let Some(action) = self.session.next_action() {
            self.carry_out(action);
        }
    }

    fn tell(&self, role: Option<LiveRole>) {
        let path = self.path.borrow().clone();
        if self.roles.try_send((path, role)).is_err() {
            log::error!("nobody tells sync who keeps a live note");
        }
    }

    fn release_role(&mut self) {
        if let Some(role) = self.held_role.take() {
            self.tell(Some(role));
        }
    }

    fn carry_out(&mut self, action: Action) {
        match action {
            Action::Send { op, payload } => {
                if let Some(room) = &self.room {
                    room.send(op, payload);
                }
            }
            Action::Compact { state, up_to } => {
                if let Some(room) = &self.room {
                    room.compact(state, up_to);
                }
            }
            Action::Close => self.room = None,
            Action::Role(role) => {
                let role = role.map(|role| match role {
                    FileRole::Leader => LiveRole::Leader,
                    FileRole::Follower => LiveRole::Follower,
                    FileRole::Waiting => LiveRole::Waiting,
                });
                let is_held = self.away_from.is_some()
                    && matches!(role, Some(LiveRole::Leader | LiveRole::Follower));
                self.held_role = role.filter(|_| is_held);
                if !is_held {
                    self.tell(role);
                }
            }
            Action::Open
            | Action::KeepCopy(_)
            | Action::Adopt(_)
            | Action::Missed(_)
            | Action::Weigh(_)
            | Action::Report(_) => {}
        }
    }
}

/// Tells sync about every new role, after the file has the text of that moment. It outlives the
/// note, so that sync hears of the end too.
async fn keep_roles(
    roles: Receiver<(SyncPath, Option<LiveRole>)>,
    document: &WeakEntity<Document>,
    sync: &Entity<VaultSync>,
    cx: &mut gpui::AsyncApp,
) {
    while let Ok((path, role)) = roles.recv().await {
        if let Ok(saved) = document.update(cx, Document::flush) {
            saved.await;
        }
        sync.read_with(cx, |sync, cx| sync.set_live_role(path, role, cx))
            .await;
    }
}

fn keep_copy(
    vault: &Vault,
    document: &WeakEntity<Document>,
    sync: &Entity<VaultSync>,
    text: String,
    is_own: bool,
    cx: &mut Context<LiveNote>,
) {
    let Some(document) = document.upgrade() else {
        return;
    };
    let (vault, path) = (vault.clone(), document.read(cx).path().clone());
    let note = path.clone();
    let kept = cx.background_spawn(async move {
        let kept = vault.keep_version(&path, &text, VersionReason::External);
        kept.inspect_err(|error| log::error!("a text of {path:?} was not kept: {error}"))
    });
    let sync = sync.clone();
    cx.spawn(async move |_, cx| {
        if kept.await.is_ok() && is_own {
            sync.update(cx, |_, cx| cx.emit(VersionKept(note)));
        }
    })
    .detach();
}
