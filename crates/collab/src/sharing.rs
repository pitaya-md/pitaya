use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant, SystemTime},
};

use sync::{
    ContentHash,
    collab::{CloseReason, FrameOp},
};

use crate::{Action, FileRole, MalformedUpdate, Session, Status};

/// How long the others can be out of reach before the note syncs as a file again, when the server
/// answers all the same.
const LONGEST_ABSENCE: Duration = Duration::from_secs(30);
/// Nobody needs to hear of a shorter one.
const SHORT_ABSENCE: Duration = Duration::from_secs(3);
/// How often the server has to refuse a connection while it answers. A single time can be the moment
/// in which it comes back.
const REFUSALS: u32 = 2;
const FIRST_RETRY: Duration = Duration::from_secs(60);
const LAST_RETRY: Duration = Duration::from_secs(10 * 60);
/// When another note may give its connection back soon.
const FIRST_TURN: Duration = Duration::from_secs(10);
const LAST_TURN: Duration = Duration::from_secs(60);
/// How long an answer of the server counts. Sync asks again after a while when it comes late.
const ANSWER_COUNTS: Duration = Duration::from_secs(10);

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

/// What the owner of a [`Sharing`] has to do, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Open,
    Send {
        op: FrameOp,
        payload: Vec<u8>,
    },
    /// See [`Action::Compact`].
    Compact {
        state: Vec<u8>,
        up_to: u64,
    },
    Close,
    /// Whether another computer writes into the note who edited it and when.
    LeaveStamps(bool),
    /// Tells sync who keeps the file, after the file has the text of this moment.
    Role(FileRole),
    /// Tells sync that the sharing ended, after the file has the text of this moment, and which
    /// texts the note had, see [`Session::held_texts`].
    Leave(Vec<ContentHash>),
    /// See [`Action::KeepCopy`].
    KeepCopy(String),
    /// See [`Action::Adopt`].
    Adopt(String),
    /// See [`Action::Missed`].
    Missed(BTreeMap<String, usize>),
    /// See [`Action::Weigh`].
    Weigh(String),
    /// See [`Action::Report`].
    Report(MalformedUpdate),
    /// Asks the server about the note, and waits for [`Sharing::hear_whether_it_answers`].
    AskServer,
    /// Asks sync whether someone changed the file since it had this text, and waits for
    /// [`Sharing::hear_whether_file_left`].
    LookAtFile(String),
    /// Ends the sharing for now, see [`Attempts::give_up`].
    GiveUp,
}

/// An open note while it is shared: a [`Session`], and when the note goes on as a file instead.
pub struct Sharing {
    /// Connections end with [`Sharing::receive_close`] or [`Sharing::receive_name`].
    pub session: Session,
    due: VecDeque<Step>,
    absent_since: Option<Instant>,
    refusals: u32,
    is_asking: bool,
    /// What everyone had when the connection ended, until it is clear that the file still has it.
    away_from: Option<String>,
    /// The role that sync hears of after that.
    held_role: Option<FileRole>,
    is_looking: bool,
}

impl Sharing {
    pub fn new(session: Session) -> Self {
        Self {
            session,
            due: VecDeque::new(),
            absent_since: None,
            refusals: 0,
            is_asking: false,
            away_from: None,
            held_role: None,
            is_looking: false,
        }
    }

    /// Whether the others get what the person writes, and the file lacks nothing of theirs.
    pub fn is_settled(&self) -> bool {
        self.session.status() == Status::Live && self.away_from.is_none()
    }

    pub fn standing(&self, attempts: &Attempts, now: Instant) -> Standing {
        match self.absent_since {
            Some(since) if since + SHORT_ABSENCE <= now => Standing::Reconnecting,
            _ if self.session.status() == Status::Live => Standing::Together,
            _ => attempts.refused.unwrap_or(Standing::Connecting),
        }
    }

    pub fn next_step(&mut self, now: Instant) -> Option<Step> {
        loop {
            if let Some(step) = self.due.pop_front() {
                return Some(step);
            }
            let Some(action) = self.session.next_action() else {
                break;
            };
            self.take(action);
        }
        self.look_at_file();
        match self.session.status() {
            Status::Live => {
                self.absent_since = None;
                self.refusals = 0;
            }
            Status::Offline(_) => {
                self.absent_since.get_or_insert(now);
                if !self.session.is_ready() {
                    return Some(Step::GiveUp);
                }
            }
            Status::Unavailable(_) => return Some(Step::GiveUp),
            Status::Connecting | Status::Closed => {}
        }
        self.due.pop_front()
    }

    /// When the note has something to do next, or stands differently.
    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        let notice = self.absent_since.map(|since| since + SHORT_ABSENCE);
        let notice = notice.filter(|notice| *notice > now);
        self.session.deadline().into_iter().chain(notice).min()
    }

    fn take(&mut self, action: Action) {
        let step = match action {
            Action::Open => Step::Open,
            Action::Send { op, payload } => Step::Send { op, payload },
            Action::Compact { state, up_to } => Step::Compact { state, up_to },
            Action::Close => Step::Close,
            Action::Role(role) => {
                let is_free = matches!(role, None | Some(FileRole::Leader));
                self.due.push_back(Step::LeaveStamps(!is_free));
                let is_held = self.away_from.is_some()
                    && matches!(role, Some(FileRole::Leader | FileRole::Follower));
                self.held_role = role.filter(|_| is_held);
                if is_held {
                    return;
                }
                match role {
                    Some(role) => Step::Role(role),
                    None => Step::Leave(self.session.held_texts()),
                }
            }
            Action::KeepCopy(text) => Step::KeepCopy(text),
            Action::Adopt(shared) => Step::Adopt(shared),
            Action::Missed(lines) => Step::Missed(lines),
            Action::Weigh(shared) => Step::Weigh(shared),
            Action::Report(problem) => Step::Report(problem),
        };
        self.due.push_back(step);
    }

    /// The connection ended, or could not be made.
    ///
    /// While nothing reaches the server, the note waits: the others get its changes when it is back,
    /// and merging files would have to guess what everyone had. Only a server that answers and still
    /// gives no connection makes the note a file.
    pub fn receive_close(&mut self, reason: CloseReason, now: Instant) {
        self.is_looking = false;
        if self.is_settled() {
            self.away_from = Some(self.session.text().to_owned());
            self.session.hold_back();
        }
        self.session.receive_close(reason, now);
        let is_long = (self.absent_since).is_some_and(|since| since + LONGEST_ABSENCE <= now);
        if is_long && !self.is_asking {
            self.is_asking = true;
            self.due.push_back(Step::AskServer);
        }
    }

    /// The note has another name. The server knows a connection by the name that the note had when it
    /// began, so another one takes its place.
    pub fn receive_name(&mut self, now: Instant) {
        self.session.receive_close(CloseReason::ServerShutdown, now);
    }

    /// Answers [`Step::AskServer`]. Returns whether to give up.
    pub fn hear_whether_it_answers(&mut self, has_answered: bool) -> bool {
        self.is_asking = false;
        if !has_answered {
            self.refusals = 0;
            return false;
        }
        if self.absent_since.is_none() {
            return false;
        }
        self.refusals += 1;
        self.refusals >= REFUSALS
    }

    /// Someone may have changed the file while nobody shared it, and that is not in the shared text.
    /// The note then becomes a file, which is merged from what everyone had. With others there it is
    /// in the shared text, because they began with the file.
    fn look_at_file(&mut self) {
        if self.session.status() != Status::Live || self.is_looking {
            return;
        }
        let Some(before) = &self.away_from else {
            return;
        };
        if self.session.is_alone() {
            let shared = self.session.met().unwrap_or(before).to_owned();
            self.is_looking = true;
            self.due.push_back(Step::LookAtFile(shared));
        } else {
            self.away_from = None;
            self.release_role();
        }
    }

    /// Answers [`Step::LookAtFile`]. A note whose file was changed has to be left.
    pub fn hear_whether_file_left(&mut self, has_left: bool) {
        self.is_looking = false;
        self.away_from = None;
        if !has_left {
            self.session.share();
            self.release_role();
        }
    }

    fn release_role(&mut self) {
        if let Some(role) = self.held_role.take() {
            self.due.push_back(Step::Role(role));
        }
    }
}

/// How often a note tried in vain to be shared, and why.
#[derive(Debug, Default)]
pub struct Attempts {
    /// Why there is no connection, although the server offers it.
    refused: Option<Standing>,
    failures: u32,
}

impl Attempts {
    /// Why a note that is not shared now could not be.
    pub fn refused(&self) -> Option<Standing> {
        self.refused
    }

    pub fn forget_refusal(&mut self) {
        self.refused = None;
    }

    /// The next time in vain counts as the first one.
    pub fn start_over(&mut self) {
        self.failures = 0;
    }

    pub fn succeed(&mut self) {
        *self = Self::default();
    }

    /// `last` is how the session was before it closed. Returns how long to wait before the next
    /// attempt.
    pub fn give_up(&mut self, last: Status, is_online: bool) -> Duration {
        let (standing, first, longest) = match last {
            Status::Offline(CloseReason::TooMany) => (Standing::TooMany, FIRST_TURN, LAST_TURN),
            _ => (Standing::OutOfReach, FIRST_RETRY, LAST_RETRY),
        };
        self.refused = is_online.then_some(standing);
        let wait = first * 2_u32.saturating_pow(self.failures);
        self.failures = (self.failures + 1).min(8);
        wait.min(longest)
    }
}

/// What the file had when the server last said that everything reached it. The clock goes on while
/// the computer sleeps.
#[derive(Debug)]
pub struct Reached<File>(Option<(File, SystemTime)>);

impl<File> Default for Reached<File> {
    fn default() -> Self {
        Self(None)
    }
}

impl<File: PartialEq> Reached<File> {
    pub fn hear(&mut self, file: File, now: SystemTime) {
        self.0 = Some((file, now));
    }

    pub fn has(&self, file: &File, now: SystemTime) -> bool {
        self.0.as_ref().is_some_and(|(reached, at)| {
            let passed = now.duration_since(*at);
            reached == file && passed.is_ok_and(|passed| passed < ANSWER_COUNTS)
        })
    }
}
