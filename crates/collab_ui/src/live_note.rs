use std::{
    cell::RefCell,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use async_channel::{Receiver, Sender};
use collab::{
    Attempts, Edit, FileRole, LocalNote, MAX_NOTE_BYTES, Me, Person, Reached, Session, Sharing,
    Standing, Status, Step,
};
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
use sync_ui::{ReachAsked, SyncAccount, TextSetAside, VaultSync};
use vault::{Revision, Vault, VersionReason};
use workspace::{Document, OpenVault, Problem};

/// How long a note keeps its connection after it went out of sight. The server gives each person
/// only a few.
const OUT_OF_SIGHT: Duration = Duration::from_secs(10);
const KEEP_AGAIN: Duration = Duration::from_secs(5);
const RENAME_PAUSE: Duration = Duration::from_secs(1);
/// How long sync has to find the shared text among the versions of the file. It may be in the middle
/// of a long round.
const LONGEST_SEARCH: Duration = Duration::from_secs(5);

#[derive(Default)]
struct LiveNotes(FxHashMap<EntityId, WeakEntity<LiveNote>>);

impl Global for LiveNotes {}

/// An open note, while others may edit it too. All views of the note share one.
pub struct LiveNote {
    vault: Vault,
    document: WeakEntity<Document>,
    sync: Entity<VaultSync>,
    state: State,
    attempts: Attempts,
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
    sharing: Sharing,
    room: Option<Room>,
    files: VaultFiles,
    /// Follows the name of the note, also for a role that is still on its way.
    path: Rc<RefCell<SyncPath>>,
    /// The text that the session and the editor both have.
    text: Snapshot,
    /// Each with the name under which the others were met.
    roles: Sender<(SyncPath, Told)>,
    question: Option<Task<()>>,
    look: Option<Task<()>>,
    weighing: Option<Task<()>>,
    reached: Arc<Mutex<Reached<Revision>>>,
    hearing: Task<()>,
    timer: Task<()>,
}

/// What sync hears about the file of a live note.
enum Told {
    Role(LiveRole),
    /// See [`Step::Leave`].
    Left(Vec<ContentHash>),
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
                joined.leave(cx.background_executor().now());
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
            attempts: Attempts::default(),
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
                joined.sharing.standing(&self.attempts, now)
            }
            // Without the server the state of sync says enough.
            State::Apart | State::Asking => (self.attempts.refused())
                .filter(|_| self.sync.read(cx).is_online())
                .unwrap_or(Standing::Alone),
        }
    }

    /// The others in the note. Their places are in the text of the editor.
    pub fn people(&self) -> Vec<Person> {
        match &self.state {
            State::Joined(joined) => joined.sharing.session.people(),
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
                if self.attempts.refused() == Some(Standing::TooMany) {
                    self.retry = None;
                    self.attempts.start_over();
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
            && joined.sharing.is_settled()
        {
            self.leave(cx);
        }
    }

    /// Shows the others where this person is.
    pub(crate) fn select(&mut self, selection: collab::Selection, cx: &mut Context<Self>) {
        self.turn(cx);
        let now = cx.background_executor().now();
        if let State::Joined(joined) = &mut self.state {
            joined.sharing.session.select(Some(selection), now);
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
            *joined.path.borrow_mut() = path;
            joined.room = None;
            joined.hearing = Task::ready(());
            let now = cx.background_executor().now();
            joined.sharing.receive_name(now);
            self.turn(cx);
        }
        self.try_to_join(cx);
    }

    fn follow_sync(&mut self, cx: &mut Context<Self>) {
        let sync = self.sync.read(cx);
        let (is_online, can_go_on) = (sync.is_online(), sync.is_running() && !sync.is_paused());
        if !can_go_on {
            self.attempts.forget_refusal();
            self.leave(cx);
        }
        if is_online && !self.was_online {
            self.attempts.start_over();
            self.retry = None;
            if let State::Joined(joined) = &mut self.state {
                joined.sharing.session.hurry(cx.background_executor().now());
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
            sharing: Sharing::new(Session::new(local, me, cx.background_executor().now())),
            room: None,
            files,
            path,
            text,
            roles,
            question: None,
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
            joined.sharing.session.close();
            self.act(cx);
            self.state = State::Apart;
            self.document
                .update(cx, |document, _| document.leave_stamps(false))
                .ok();
            cx.notify();
        }
    }

    fn give_up(&mut self, cx: &mut Context<Self>) {
        let last = match &self.state {
            State::Joined(joined) => joined.sharing.session.status(),
            State::Apart | State::Asking => Status::Closed,
        };
        self.leave(cx);
        let is_online = self.sync.read(cx).is_online();
        let wait = self.attempts.give_up(last, is_online);
        self.retry = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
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
        let is_taken = joined.sharing.session.edit_all(edits.collect(), now);
        joined.text = buffer.snapshot();
        // The server may have taken the right to write away before the app knows it.
        if !is_taken {
            return self.give_up(cx);
        }
        joined.sharing.session.advance(now);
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
        if !joined.sharing.is_settled() {
            return;
        }
        let (file, answer) = (asked.file, asked.answer.clone());
        let is_known = joined.reached.lock().has(&file, SystemTime::now());
        if !is_known {
            joined.sharing.session.send_now();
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
                reached.lock().hear(file, SystemTime::now());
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
        let session = &mut joined.sharing.session;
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
                joined.sharing.receive_close(reason, now);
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
                let edits = joined.sharing.session.weigh(&shared, is_newer, now);
                this.follow_others(edits, cx);
            })
            .ok();
        })
    }

    fn ask_server(joined: &Joined, cx: &Context<Self>) -> Task<()> {
        let (files, path) = (joined.files.clone(), joined.path.borrow().clone());
        let answered = cx.background_spawn(async move {
            !matches!(files.info(&path), Err(error) if error.is_temporary())
        });
        cx.spawn(async move |this, cx| {
            let has_answered = answered.await;
            this.update(cx, |this, cx| {
                let State::Joined(joined) = &mut this.state else {
                    return;
                };
                joined.question = None;
                if joined.sharing.hear_whether_it_answers(has_answered) {
                    this.give_up(cx);
                }
            })
            .ok();
        })
    }

    fn look_at_file(
        joined: &Joined,
        shared: String,
        sync: &Entity<VaultSync>,
        cx: &Context<Self>,
    ) -> Task<()> {
        let path = joined.path.borrow().clone();
        let has_left = sync.read(cx).has_left_shared(path, shared, cx);
        cx.spawn(async move |this, cx| {
            let has_left = has_left.await;
            this.update(cx, |this, cx| {
                let State::Joined(joined) = &mut this.state else {
                    return;
                };
                joined.look = None;
                joined.sharing.hear_whether_file_left(has_left);
                if has_left {
                    this.leave(cx);
                } else {
                    this.turn(cx);
                }
            })
            .ok();
        })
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
        let expected = joined.sharing.session.text().len();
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
        let now = cx.background_executor().now();
        while let Some(step) = joined.sharing.next_step(now) {
            match step {
                Step::Open => joined.hearing = Self::open_room(joined, &self.sync, cx),
                Step::LeaveStamps(leaves_stamps) => {
                    self.document
                        .update(cx, |document, _| document.leave_stamps(leaves_stamps))
                        .ok();
                }
                Step::Send { .. }
                | Step::Compact { .. }
                | Step::Close
                | Step::Role(_)
                | Step::Leave(_) => {
                    joined.carry_out(step);
                }
                Step::KeepCopy(text) => {
                    // The other case is an older state that the server still had.
                    let is_own = *own.to_string() == *text;
                    keep_copy(&self.vault, &self.document, &self.sync, text, is_own, cx);
                }
                Step::Adopt(shared) => {
                    let path = joined.path.borrow().clone();
                    (self.sync.read(cx)).adopt_shared(path, shared);
                }
                Step::Missed(lines) => {
                    let path = joined.path.borrow().clone();
                    self.sync.read(cx).hear_missed(path, lines);
                }
                Step::Weigh(shared) => {
                    joined.weighing = Some(Self::weigh(joined, shared, &self.sync, cx));
                }
                Step::Report(problem) => log::warn!("a live note: {problem}"),
                Step::AskServer => joined.question = Some(Self::ask_server(joined, cx)),
                Step::LookAtFile(shared) => {
                    joined.look = Some(Self::look_at_file(joined, shared, &self.sync, cx));
                }
                Step::GiveUp => return self.give_up(cx),
            }
        }
        let State::Joined(joined) = &mut self.state else {
            return;
        };
        cx.notify();
        if joined.sharing.session.status() == Status::Live {
            self.attempts.succeed();
        }
        if let Some(due) = joined.sharing.deadline(now) {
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
        let is_known = joined.sharing.session.is_ready();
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
    fn leave(&mut self, now: Instant) {
        self.sharing.session.close();
        while let Some(step) = self.sharing.next_step(now) {
            self.carry_out(step);
        }
    }

    fn tell(&self, told: Told) {
        let path = self.path.borrow().clone();
        if self.roles.try_send((path, told)).is_err() {
            log::error!("nobody tells sync who keeps a live note");
        }
    }

    fn carry_out(&mut self, step: Step) {
        match step {
            Step::Send { op, payload } => {
                if let Some(room) = &self.room {
                    room.send(op, payload);
                }
            }
            Step::Compact { state, up_to } => {
                if let Some(room) = &self.room {
                    room.compact(state, up_to);
                }
            }
            Step::Close => self.room = None,
            Step::Role(role) => {
                self.tell(Told::Role(match role {
                    FileRole::Leader => LiveRole::Leader,
                    FileRole::Follower => LiveRole::Follower,
                    FileRole::Waiting => LiveRole::Waiting,
                }));
            }
            Step::Leave(held) => self.tell(Told::Left(held)),
            Step::Open
            | Step::KeepCopy(_)
            | Step::Adopt(_)
            | Step::Missed(_)
            | Step::Weigh(_)
            | Step::Report(_)
            | Step::LeaveStamps(_)
            | Step::AskServer
            | Step::LookAtFile(_)
            | Step::GiveUp => {}
        }
    }
}

/// Tells sync about every new role, after the file has the text of that moment. It outlives the
/// note, so that sync hears of the end too.
async fn keep_roles(
    roles: Receiver<(SyncPath, Told)>,
    document: &WeakEntity<Document>,
    sync: &Entity<VaultSync>,
    cx: &mut gpui::AsyncApp,
) {
    while let Ok((path, told)) = roles.recv().await {
        if let Ok(saved) = document.update(cx, Document::flush) {
            saved.await;
        }
        let told = sync.read_with(cx, |sync, cx| match told {
            Told::Role(role) => sync.set_live_role(path, Some(role), cx),
            Told::Left(held) => {
                sync.hear_held(path.clone(), held);
                sync.set_live_role(path, None, cx)
            }
        });
        told.await;
    }
}

/// Tries again until the history has the text, also when the note is closed by then.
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
    let (vault, sync) = (vault.clone(), sync.clone());
    let note = document.read(cx).path().clone();
    let text: Arc<str> = text.into();
    cx.spawn(async move |_, cx| {
        let mut has_failed = false;
        loop {
            let kept = cx.background_spawn({
                let (vault, note, text) = (vault.clone(), note.clone(), text.clone());
                async move { vault.keep_version(&note, &text, VersionReason::External) }
            });
            let kept = kept.await;
            let is_kept = kept.is_ok();
            if let Err(error) = kept
                && !has_failed
            {
                log::error!("a text of {note:?} was not kept: {error}");
            }
            if is_own && (is_kept || !has_failed) {
                let (note, text) = (note.clone(), text.clone());
                let set_aside = TextSetAside {
                    note,
                    text,
                    is_kept,
                };
                sync.update(cx, |_, cx| cx.emit(set_aside));
            }
            if is_kept {
                return;
            }
            has_failed = true;
            cx.background_executor().timer(KEEP_AGAIN).await;
        }
    })
    .detach();
}
