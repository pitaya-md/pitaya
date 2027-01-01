use std::{
    collections::{BTreeMap, VecDeque},
    mem,
    ops::Range,
    time::{Duration, Instant},
};

use merge::{Merge, merge_into_older};
use sync::{
    ContentHash,
    collab::{CloseReason, ControlMessage, FrameOp, Peer, ServerFrame},
};
use yrs::{StateVector, merge_updates_v1, updates::decoder::Decode};

use crate::{
    Edit, MalformedUpdate, Me, Person, Selection, SharedNote,
    presence::{Marks, Presence},
    shared_note::{differences, with_edits},
};

/// Larger notes are not edited together.
pub const MAX_NOTE_BYTES: usize = 1024 * 1024;

const MAX_COMPACT_BYTES: usize = 1_468_006;
/// Who keeps the file sends it after a pause in the typing, so the text it has is a recent one.
const MAX_HELD_TEXTS: usize = 256;
const FLUSH_AFTER: Duration = Duration::from_millis(40);
const FLUSH_BYTES: usize = 64 * 1024;
const PRESENCE_PAUSE: Duration = Duration::from_millis(100);
const HANDSHAKE: Duration = Duration::from_secs(5);
/// How long several people have to hear that each of them can keep the file.
const AGREEMENT: Duration = Duration::from_secs(1);
const FIRST_RECONNECT: Duration = Duration::from_secs(1);
const LAST_RECONNECT: Duration = Duration::from_secs(30);
/// An update without a change still has this many bytes.
const EMPTY_UPDATE: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Connecting,
    Live,
    /// It connects again by itself.
    Offline(CloseReason),
    /// It does not connect again. Also when another note has taken the place of the one that was
    /// shared, because the two texts have nothing in common to make one of them.
    Unavailable(CloseReason),
    Closed,
}

/// Who keeps the file of the note in sync while several people edit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileRole {
    Leader,
    Follower,
    /// Without a connection, nobody knows whether the file has what the others write.
    Waiting,
}

/// What the owner of a [`Session`] has to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Open,
    Send {
        op: FrameOp,
        payload: Vec<u8>,
    },
    /// Lets the server replace the updates up to `up_to` with one state.
    Compact {
        state: Vec<u8>,
        up_to: u64,
    },
    Close,
    /// `None` leaves the file to the sync of this computer alone.
    Role(Option<FileRole>),
    /// Another text takes the place of this one, which may be nowhere else. It belongs in the
    /// history of the note.
    KeepCopy(String),
    /// The others have this text, and it takes the place of the file here. They may lack what the
    /// file has, so nothing of the file counts as deleted before it was merged with this text.
    Adopt(String),
    /// The lines that the shared text had while there was no connection, and the most copies of each
    /// one that it had at once. Some are gone by now.
    Missed(BTreeMap<String, usize>),
    /// Nobody else is there, and the server has this other text. The session waits for
    /// [`Session::weigh`] to hear whether the file on the server came after it.
    Weigh(String),
    /// Something that arrived cannot be read. The session goes on without it.
    Report(MalformedUpdate),
}

/// This computer's part in a note that several people edit.
///
/// Until the first connection is ready, the text is the note as it is on this computer. After that
/// it is the text that everyone shares, also while the connection is down.
pub struct Session {
    note: SharedNote,
    presence: Presence,
    me: Me,
    status: Status,
    /// The text of this computer, until the shared one takes its place.
    local: Option<LocalNote>,
    connection: Connection,
    reconnect_at: Option<Instant>,
    failures: u32,
    can_write: bool,
    file: FileHere,
    role: Option<FileRole>,
    marks: Option<Marks>,
    actions: VecDeque<Action>,
    /// What the server had when the last connection was ready.
    met: Option<String>,
    /// Whether to say nothing at first when nobody else is there.
    is_careful: bool,
    /// What the server knew, while it has not heard of the rest.
    held_back: Option<StateVector>,
    held_texts: VecDeque<ContentHash>,
}

/// The note as it is on this computer, before anyone shares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalNote {
    pub text: String,
    /// The version of the file that it comes from.
    pub known: String,
    /// Whether that is the newest one on the server.
    pub is_current: bool,
}

/// How the file of this computer stands to the shared text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileHere {
    Shared,
    /// It can have something that the shared text lacks.
    Other,
    /// It had, and this computer keeps the file from this time on, unless someone else does.
    Offered(Instant),
}

/// What is true only while one connection lasts.
#[derive(Default)]
struct Connection {
    client_id: Option<String>,
    up_to: u64,
    peers: Vec<Peer>,
    /// What the server sent so far. `None` once it sent everything it had.
    arriving: Option<SharedNote>,
    /// The lines that it lost while it arrived, and the most copies of each one.
    gone: BTreeMap<String, usize>,
    is_weighing: bool,
    /// Whether the server has something that cannot be read here. It must stay there.
    is_incomplete: bool,
    pending: Vec<Vec<u8>>,
    flush_at: Option<Instant>,
    is_presence_due: bool,
    presence_after: Option<Instant>,
    handshake_until: Option<Instant>,
}

impl Session {
    pub fn new(local: LocalNote, me: Me, now: Instant) -> Self {
        let note = SharedNote::default();
        let mut session = Self {
            presence: Presence::new(note.client(), now),
            note,
            me,
            status: Status::Connecting,
            local: Some(local),
            connection: Connection::default(),
            reconnect_at: None,
            failures: 0,
            can_write: false,
            file: FileHere::Shared,
            role: None,
            marks: None,
            actions: VecDeque::new(),
            met: None,
            is_careful: false,
            held_back: None,
            held_texts: VecDeque::new(),
        };
        session.open();
        session.update_role();
        session
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn role(&self) -> Option<FileRole> {
        self.role
    }

    pub fn can_write(&self) -> bool {
        self.can_write
    }

    /// Whether [`Session::text`] is what everyone shares.
    pub fn is_ready(&self) -> bool {
        self.local.is_none()
    }

    pub fn text(&self) -> &str {
        match &self.local {
            Some(local) => &local.text,
            None => self.note.text(),
        }
    }

    /// The shared text as the server had it when the last connection was ready. `None` when nobody
    /// had written in it there.
    pub fn met(&self) -> Option<&str> {
        self.met.as_deref()
    }

    /// Waits for [`Session::share`] after the next connection, unless others are there. The name on
    /// the server can belong to another note by then.
    pub fn hold_back(&mut self) {
        self.is_careful = true;
    }

    /// Sends what the server does not have.
    pub fn share(&mut self) {
        self.is_careful = false;
        if let Some(known) = self.held_back.take().filter(|_| self.can_write) {
            let missing = self.note.state_since(&known);
            if missing.len() > EMPTY_UPDATE {
                self.send(FrameOp::Update, missing);
            }
        }
    }

    /// Whether nobody else is connected.
    pub fn is_alone(&self) -> bool {
        self.connection.peers.is_empty()
    }

    pub fn people(&self) -> Vec<Person> {
        if self.is_ready() {
            self.presence.people(&self.connection.peers, &self.note)
        } else {
            Vec::new()
        }
    }

    pub fn next_action(&mut self) -> Option<Action> {
        self.actions.pop_front()
    }

    /// When [`Session::advance`] has something to do next.
    pub fn deadline(&self) -> Option<Instant> {
        if !self.is_live() {
            return self.reconnect_at;
        }
        let connection = &self.connection;
        let offered_until = match self.file {
            FileHere::Offered(until) => Some(until),
            FileHere::Shared | FileHere::Other => None,
        };
        let presence_at = (connection.is_presence_due)
            .then_some(connection.presence_after)
            .flatten();
        [
            connection.flush_at,
            presence_at,
            connection.handshake_until,
            offered_until,
            self.presence.forget_at(),
            Some(self.presence.renew_at()),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Changes the text here. The place is one in [`Session::text`]. It returns `false`, and changes
    /// nothing, when this person may only read.
    #[must_use]
    pub fn edit(&mut self, range: Range<usize>, insert: &str, now: Instant) -> bool {
        if let Some(local) = &mut self.local {
            local.text.replace_range(range, insert);
            return true;
        }
        if !self.can_write {
            return false;
        }
        let update = self.note.edit(range, insert);
        self.queue(update, now);
        self.advance(now);
        true
    }

    /// Makes several changes at once, as [`SharedNote::edit_all`] does. It returns `false`, and
    /// changes nothing, when this person may only read or the changes do not fit the text.
    #[must_use]
    pub fn edit_all(&mut self, edits: Vec<Edit>, now: Instant) -> bool {
        if edits.is_empty() {
            return true;
        }
        if let Some(local) = &mut self.local {
            let Some(text) = with_edits(&local.text, &edits) else {
                return false;
            };
            local.text = text;
            return true;
        }
        if !self.can_write {
            return false;
        }
        let Some(update) = self.note.edit_all(edits) else {
            return false;
        };
        self.queue(update, now);
        self.advance(now);
        true
    }

    /// Takes a text that another app wrote into the file, as [`Session::edit`] does.
    #[must_use]
    pub fn replace(&mut self, text: &str, now: Instant) -> bool {
        if self.text() == text {
            return true;
        }
        if let Some(local) = &mut self.local {
            text.clone_into(&mut local.text);
            return true;
        }
        if !self.can_write {
            return false;
        }
        let update = self.note.replace(text);
        self.queue(update, now);
        self.advance(now);
        true
    }

    pub fn select(&mut self, selection: Option<Selection>, now: Instant) {
        if !self.is_ready() {
            return;
        }
        let marks = selection.and_then(|selection| Marks::new(&self.note, selection));
        if self.marks != marks {
            self.marks = marks;
            self.renew_presence(now);
            self.advance(now);
        }
    }

    /// Sends what waits for a pause in typing.
    pub fn send_now(&mut self) {
        if self.is_live() {
            self.flush();
        }
    }

    /// Returns what became different in [`Session::text`].
    pub fn receive_message(&mut self, message: ControlMessage, now: Instant) -> Vec<Edit> {
        let mut edits = Vec::new();
        match message {
            ControlMessage::Welcome {
                client_id,
                me,
                up_to,
                peers,
            } => {
                let client_id = client_id.unwrap_or(me.client_id);
                self.can_write = me.can_write;
                self.connection.up_to = up_to;
                self.connection.peers = peers;
                self.connection
                    .peers
                    .retain(|peer| peer.client_id != client_id);
                self.connection.client_id = Some(client_id);
            }
            ControlMessage::Synced if self.connection.arriving.is_some() => {
                edits = self.enter(now);
            }
            ControlMessage::PeerJoined { peer } => {
                let peers = &mut self.connection.peers;
                peers.retain(|known| known.client_id != peer.client_id);
                peers.push(peer);
                self.connection.is_presence_due = true;
                self.connection.handshake_until = Some(now + HANDSHAKE);
            }
            ControlMessage::PeerLeft { client_id } => {
                self.presence.forget_session(&client_id);
                let peers = &mut self.connection.peers;
                peers.retain(|known| known.client_id != client_id);
            }
            ControlMessage::Synced | ControlMessage::Ping | ControlMessage::Unknown => {}
        }
        self.advance(now);
        edits
    }

    /// Returns what became different in [`Session::text`].
    pub fn receive_frame(&mut self, frame: ServerFrame<'_>, now: Instant) -> Vec<Edit> {
        let mut edits = Vec::new();
        match frame.op {
            FrameOp::SyncStep2 | FrameOp::Update if self.held_back.is_some() => {
                // Someone else is here now, and that decides which note this is.
                self.actions.push_back(Action::Close);
                self.receive_close(CloseReason::Network, now);
            }
            FrameOp::SyncStep2 | FrameOp::Update => {
                let note = self.connection.arriving.as_mut().unwrap_or(&mut self.note);
                let applied = note.apply(frame.payload);
                if let Some(problem) = applied.problem {
                    self.connection.is_incomplete = true;
                    self.actions.push_back(Action::Report(problem));
                }
                if self.connection.arriving.is_some() {
                    for (line, copies) in applied.gone {
                        let most = self.connection.gone.entry(line).or_default();
                        *most = copies.max(*most);
                    }
                } else if self.is_ready() {
                    edits = applied.edits;
                    self.remember_text();
                }
            }
            FrameOp::Awareness => match self.presence.receive(frame.sender, frame.payload, now) {
                Ok(true) => self.renew_presence(now),
                Ok(false) => {}
                Err(problem) => self.actions.push_back(Action::Report(problem)),
            },
            FrameOp::SyncStep1 => self.answer(frame.sender, frame.payload),
        }
        self.advance(now);
        edits
    }

    /// Something arrived that the key of the vault does not open.
    pub fn receive_unreadable(&mut self) {
        self.connection.is_incomplete = true;
        let problem = "the key of the vault does not open it".to_owned();
        self.actions
            .push_back(Action::Report(MalformedUpdate(problem)));
    }

    /// The connection ended, or could not be made.
    pub fn receive_close(&mut self, reason: CloseReason, now: Instant) {
        if self.status == Status::Closed {
            return;
        }
        self.forget_connection();
        if reason.is_temporary() {
            self.status = Status::Offline(reason);
            let wait = FIRST_RECONNECT * 2_u32.saturating_pow(self.failures);
            let jitter = 0.8 + rand::random::<f64>() * 0.4;
            let wait = wait.min(LAST_RECONNECT).mul_f64(jitter);
            self.reconnect_at = Some(now + wait.min(LAST_RECONNECT));
            // One minute is past the longest wait, so more failures make no difference.
            self.failures = (self.failures + 1).min(6);
        } else {
            self.status = Status::Unavailable(reason);
        }
        self.update_role();
    }

    /// Connects now instead of after the pause, because the server can be reached again.
    pub fn hurry(&mut self, now: Instant) {
        if matches!(self.status, Status::Offline(_)) {
            self.reconnect_at = Some(now);
            self.failures = 0;
            self.advance(now);
        }
    }

    /// Leaves the note. The owner still has to do the last actions.
    pub fn close(&mut self) {
        if self.status == Status::Closed {
            return;
        }
        if self.is_live() {
            self.flush();
            let is_last_writer =
                self.can_write && !self.connection.peers.iter().any(|peer| peer.can_write);
            if is_last_writer && !self.connection.is_incomplete && self.held_back.is_none() {
                let state = self.note.state_since(&StateVector::default());
                if state.len() <= MAX_COMPACT_BYTES {
                    let up_to = self.connection.up_to;
                    self.actions.push_back(Action::Compact { state, up_to });
                }
            }
            self.presence.renew(self.presence.renew_at());
            let leaving = self.presence.encode_leaving();
            self.send(FrameOp::Awareness, leaving);
        }
        if matches!(self.status, Status::Connecting | Status::Live) {
            self.actions.push_back(Action::Close);
        }
        self.forget_connection();
        self.reconnect_at = None;
        self.status = Status::Closed;
        self.update_role();
    }

    /// Does what is due by now.
    pub fn advance(&mut self, now: Instant) {
        if self.reconnect_at.is_some_and(|at| at <= now) {
            self.open();
        }
        if self.is_live() {
            self.presence.forget_silent(now);
            let connection = &mut self.connection;
            if connection.handshake_until.is_some_and(|until| until <= now) {
                connection.handshake_until = None;
            }
            if connection.flush_at.is_some_and(|at| at <= now) {
                self.flush();
            }
            if self.presence.renew_at() <= now {
                self.renew_presence(now);
            }
            self.take_over_file(now);
            self.send_presence(now);
        }
        self.update_role();
    }

    fn is_live(&self) -> bool {
        self.status == Status::Live
    }

    fn open(&mut self) {
        self.reconnect_at = None;
        self.status = Status::Connecting;
        self.connection.arriving = Some(SharedNote::default());
        self.actions.push_back(Action::Open);
    }

    /// Without anyone else there, only the versions on the server tell which text is newer: someone
    /// whose connection broke may have written more than any file has.
    fn enter(&mut self, now: Instant) -> Vec<Edit> {
        let arriving = self.connection.arriving.as_ref();
        let other = self.local.as_ref().zip(arriving).filter(|(local, server)| {
            let is_other = !server.is_new() && server.text() != local.known;
            is_other && server.text() != local.text && self.may_replace_shared(local)
        });
        if let Some((_, server)) = other {
            self.connection.is_weighing = true;
            self.actions
                .push_back(Action::Weigh(server.text().to_owned()));
            return Vec::new();
        }
        self.become_live(false, now)
    }

    /// Answers [`Action::Weigh`]. Returns what became different in [`Session::text`].
    pub fn weigh(&mut self, shared: &str, is_file_newer: bool, now: Instant) -> Vec<Edit> {
        let connection = &mut self.connection;
        if !mem::take(&mut connection.is_weighing) {
            return Vec::new();
        }
        let is_same = |server: &SharedNote| server.text() == shared;
        let edits = if connection.arriving.as_ref().is_some_and(is_same) {
            self.become_live(is_file_newer, now)
        } else {
            self.enter(now)
        };
        self.advance(now);
        edits
    }

    fn may_replace_shared(&self, local: &LocalNote) -> bool {
        self.is_alone() && self.can_write && local.is_current
    }

    fn become_live(&mut self, is_file_newer: bool, now: Instant) -> Vec<Edit> {
        let server = self.connection.arriving.take().unwrap_or_default();
        if self.is_ready() && !self.note.shares_history_with(&server) {
            self.forget_connection();
            self.actions.push_back(Action::Close);
            self.status = Status::Unavailable(CloseReason::Normal);
            return Vec::new();
        }
        self.met = (!server.is_new()).then(|| server.text().to_owned());
        self.tell_missed(server.text());
        let known = server.state_vector();
        let news = server.state_since(&self.note.state_vector());
        let before = self.note.text().to_owned();
        let applied = self.note.apply(&news);
        let edits = match self.local.take() {
            Some(local) => self.reconcile(local, is_file_newer),
            None => self.follow(server, &before, applied.edits),
        };
        self.status = Status::Live;
        self.failures = 0;
        self.held_back = Some(known);
        if !self.is_careful || !self.is_alone() {
            self.share();
        }
        self.remember_text();
        self.send(FrameOp::SyncStep1, self.note.encoded_state_vector());
        self.connection.handshake_until = Some(now + HANDSHAKE);
        self.renew_presence(now);
        edits
    }

    /// `server` is the shared text as it is there. What this computer deleted since it was cut off is
    /// in it too.
    fn tell_missed(&mut self, server: &str) {
        let mut missed = mem::take(&mut self.connection.gone);
        if !self.is_ready() || self.connection.is_incomplete {
            return;
        }
        let mut copies = BTreeMap::<&str, usize>::new();
        for line in server.lines() {
            *copies.entry(line).or_default() += 1;
        }
        for (line, copies) in copies {
            let most = missed.entry(line.to_owned()).or_default();
            *most = copies.max(*most);
        }
        self.actions.push_back(Action::Missed(missed));
    }

    /// Makes one text of the note on this computer and the shared one.
    fn reconcile(&mut self, local: LocalNote, is_file_newer: bool) -> Vec<Edit> {
        let is_changed = local.text != local.known;
        if self.note.is_new() {
            self.note.seed(&local.text);
            if is_changed && !self.can_write {
                self.actions.push_back(Action::KeepCopy(local.text));
            }
            return Vec::new();
        }
        let shared = self.note.text().to_owned();
        if shared == local.text {
            return Vec::new();
        }
        if is_file_newer && self.may_replace_shared(&local) {
            self.actions.push_back(Action::KeepCopy(shared));
            self.note.replace(&local.text);
            return Vec::new();
        }
        if is_changed {
            match self.with_changes(&local, &shared) {
                Some(text) => drop(self.note.replace(&text)),
                None => (self.actions).push_back(Action::KeepCopy(local.text.clone())),
            }
        }
        if shared != local.known {
            if !self.is_alone() {
                self.file = FileHere::Other;
            }
            self.actions.push_back(Action::Adopt(shared));
        }
        differences(&local.text, self.note.text())
    }

    /// The shared text with what was written here before the connection was ready. `None` when the
    /// others changed the same lines, or this person may only read.
    fn with_changes(&self, local: &LocalNote, shared: &str) -> Option<String> {
        let (known, text) = (local.known.as_bytes(), local.text.as_bytes());
        match merge_into_older(known, text, shared.as_bytes()) {
            Merge::Clean(merged) if self.can_write => String::from_utf8(merged.into_owned()).ok(),
            Merge::Clean(_) | Merge::Conflict(_) => None,
        }
    }

    /// Takes the text of the server when this person lost the right to change it meanwhile, because
    /// nobody would ever get what was written here. `news` made this note from the text `before`.
    fn follow(&mut self, server: SharedNote, before: &str, news: Vec<Edit>) -> Vec<Edit> {
        if self.can_write || server.is_new() || self.note.text() == server.text() {
            return news;
        }
        let edits = differences(before, server.text());
        let lost = mem::replace(&mut self.note, server);
        self.held_texts.clear();
        self.marks = None;
        self.actions
            .push_back(Action::KeepCopy(lost.text().to_owned()));
        edits
    }

    /// Tells someone who joined what the server did not have. One computer is enough for that.
    fn answer(&mut self, asking: &str, known: &[u8]) {
        let can_answer = self.keeps_file() && self.held_back.is_none();
        if !self.is_live() || !self.presence.is_elected(can_answer, Some(asking)) {
            return;
        }
        match StateVector::decode_v1(known) {
            Ok(known) => {
                let missing = self.note.state_since(&known);
                if missing.len() > EMPTY_UPDATE {
                    self.send(FrameOp::Update, missing);
                }
            }
            Err(error) => {
                let problem = MalformedUpdate(error.to_string());
                self.actions.push_back(Action::Report(problem));
            }
        }
    }

    fn queue(&mut self, update: Vec<u8>, now: Instant) {
        let can_send = self.is_live() && self.can_write && self.held_back.is_none();
        if !can_send || update.len() <= EMPTY_UPDATE {
            return;
        }
        let connection = &mut self.connection;
        connection.pending.push(update);
        connection.flush_at.get_or_insert(now + FLUSH_AFTER);
        if connection.pending.iter().map(Vec::len).sum::<usize>() >= FLUSH_BYTES {
            self.flush();
        }
    }

    fn flush(&mut self) {
        self.connection.flush_at = None;
        let mut updates = mem::take(&mut self.connection.pending);
        if !updates.is_empty() {
            self.remember_text();
        }
        if updates.len() > 1
            && let Ok(merged) = merge_updates_v1(&updates)
        {
            updates = vec![merged];
        }
        for update in updates {
            self.send(FrameOp::Update, update);
        }
    }

    /// The last texts that the shared note had here. What it has now continues each of them.
    pub fn held_texts(&self) -> Vec<ContentHash> {
        self.held_texts.iter().copied().collect()
    }

    fn remember_text(&mut self) {
        let content = ContentHash::of(self.note.text().as_bytes());
        if self.held_texts.back() == Some(&content) {
            return;
        }
        if self.held_texts.len() == MAX_HELD_TEXTS {
            self.held_texts.pop_front();
        }
        self.held_texts.push_back(content);
    }

    fn renew_presence(&mut self, now: Instant) {
        self.presence.renew(now);
        self.connection.is_presence_due = true;
    }

    fn send_presence(&mut self, now: Instant) {
        let connection = &mut self.connection;
        let may_send = connection.presence_after.is_none_or(|after| after <= now);
        if !connection.is_presence_due || !may_send {
            return;
        }
        connection.is_presence_due = false;
        connection.presence_after = Some(now + PRESENCE_PAUSE);
        let session = connection.client_id.as_deref();
        let keeps_file = self.me.syncs_files && self.file != FileHere::Other;
        let state = (self.presence).encode_own(
            &self.me,
            session,
            self.can_write,
            keeps_file,
            self.marks.as_ref(),
        );
        self.send(FrameOp::Awareness, state);
    }

    fn send(&mut self, op: FrameOp, payload: Vec<u8>) {
        self.actions.push_back(Action::Send { op, payload });
    }

    fn forget_connection(&mut self) {
        self.connection = Connection::default();
        self.held_back = None;
        self.presence.forget_all();
    }

    /// Whether this computer can be the one that keeps the file. Someone who brought another text
    /// leaves that to those who were there: they know what the shared text started from, so they can
    /// merge the file with it.
    fn keeps_file(&self) -> bool {
        self.can_write && self.me.syncs_files && self.file == FileHere::Shared
    }

    /// Without anyone who keeps the file, those who brought another text can do it too. They say so
    /// first, so that several of them agree on one.
    fn take_over_file(&mut self, now: Instant) {
        match self.file {
            FileHere::Other if !self.waits_for_writer() && !self.presence.has_file_keeper() => {
                self.file = FileHere::Offered(now + AGREEMENT);
                self.renew_presence(now);
            }
            FileHere::Offered(until) if until <= now => self.file = FileHere::Shared,
            FileHere::Shared | FileHere::Other | FileHere::Offered(_) => {}
        }
    }

    /// Whether someone who may keep the file has just come and did not say yet if they do.
    fn waits_for_writer(&self) -> bool {
        let mut peers = self.connection.peers.iter();
        self.connection.handshake_until.is_some()
            && peers.any(|peer| peer.can_write && !self.presence.knows(&peer.client_id))
    }

    fn update_role(&mut self) {
        let role = match self.status {
            Status::Unavailable(_) | Status::Closed => None,
            Status::Connecting | Status::Offline(_) => Some(FileRole::Waiting),
            Status::Live => {
                if !self.waits_for_writer() && self.presence.is_elected(self.keeps_file(), None) {
                    Some(FileRole::Leader)
                } else {
                    Some(FileRole::Follower)
                }
            }
        };
        if self.role != role {
            self.role = role;
            self.actions.push_back(Action::Role(role));
        }
    }
}
