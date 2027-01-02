use agent::{
    Attached, Conversation, Ended, Lent, Pip, Progress, Stop, ThreadId, Threads, TurnError,
};
use futures::{FutureExt, future::Shared};
use gpui::{App, AppContext, Context, Entity, SharedString, Subscription, Task, WeakEntity};
use language::tr;
use language_model::{Call, Item, ModelError};
use vault::{Vault, VaultPath};
use workspace::{Followed, OpenVaultEvent};

use crate::{AccountState, Chats, PipAccount, on_own_thread, sentence};

/// One conversation as the panel shows it, also while Pip answers.
pub struct Chat {
    id: ThreadId,
    title: SharedString,
    /// Nothing while a turn has it.
    pip: Option<Pip>,
    lent: Lent,
    items: Vec<Item>,
    attached: Vec<Attached>,
    turn: Option<Turn>,
    problem: Option<Problem>,
    /// The folder that Pip wants to read, as the model wrote it.
    asks_for: Option<SharedString>,
    /// What Pip lost since the last question without a word of the person.
    lost: Vec<VaultPath>,
    threads: Threads,
    chats: WeakEntity<Chats>,
    /// The sign-in that answered last.
    session: usize,
    /// Writes the file. The next one waits for it, so that an older text never lands last.
    keeping: Shared<Task<()>>,
}

struct Turn {
    stop: Stop,
    live: Vec<Live>,
    _account: Subscription,
}

enum News {
    /// The question is on the disk.
    Kept,
    Progress(Progress),
}

/// What came since the turn began.
#[derive(Clone, Debug, PartialEq)]
pub enum Live {
    Text(String),
    Call { call: Call, worked: Option<bool> },
}

/// Why the last turn has no answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The person stopped Pip, or it worked for long. The person decides if it goes on.
    Paused(SharedString),
    /// Only the settings of the account help.
    LimitReached(SharedString),
    Failed(SharedString),
}

impl Chat {
    pub(crate) fn open(
        vault: Vault,
        conversation: Conversation,
        threads: Threads,
        chats: WeakEntity<Chats>,
        cx: &mut App,
    ) -> Result<Entity<Self>, impl std::fmt::Display + use<>> {
        let mut lost = conversation.attached().to_vec();
        Pip::open(vault, conversation).map(|pip| {
            cx.new(|_| {
                let conversation = pip.conversation();
                lost.retain(|attached| !conversation.attached().contains(attached));
                let mut lost: Vec<_> = lost.into_iter().map(|attached| attached.note).collect();
                lost.dedup();
                Self {
                    id: conversation.id(),
                    title: conversation.title().into(),
                    lent: pip.lent().clone(),
                    items: conversation.items().to_vec(),
                    attached: conversation.attached().to_vec(),
                    pip: Some(pip),
                    turn: None,
                    problem: None,
                    asks_for: None,
                    lost,
                    threads,
                    chats,
                    session: 0,
                    keeping: Task::ready(()).shared(),
                }
            })
        })
    }

    pub fn id(&self) -> ThreadId {
        self.id
    }

    pub fn title(&self) -> &SharedString {
        &self.title
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn attached(&self) -> &[Attached] {
        &self.attached
    }

    /// What Pip can still open here, so that the person can take it back.
    pub fn lent(&self) -> Vec<VaultPath> {
        self.lent.places()
    }

    pub fn live(&self) -> &[Live] {
        self.turn.as_ref().map_or(&[], |turn| &turn.live)
    }

    pub fn problem(&self) -> Option<&Problem> {
        self.problem.as_ref()
    }

    /// The person answers with [`Chat::answer_request`], or goes on with another question.
    pub fn asks_for(&self) -> Option<&SharedString> {
        self.asks_for.as_ref()
    }

    /// What Pip could open until it was deleted or replaced.
    pub fn lost(&self) -> &[VaultPath] {
        &self.lost
    }

    pub fn is_running(&self) -> bool {
        self.turn.is_some()
    }

    pub fn stop(&self) {
        if let Some(turn) = &self.turn {
            turn.stop.stop();
        }
    }

    /// Counts at once, also in a turn that runs.
    pub fn take_back(&mut self, note: &VaultPath, cx: &mut Context<Self>) {
        self.lent.take_back(note);
        self.attached.retain(|attached| attached.note != *note);
        self.follow_lent(cx);
    }

    /// Keeps what is lent with its file. What takes the name of a lent note or folder is another one.
    pub(crate) fn follow_places(&mut self, event: &OpenVaultEvent, cx: &mut Context<Self>) {
        let mut has_changed = false;
        for place in self.lent.places() {
            match Followed::after(event, &place) {
                Followed::Same => continue,
                Followed::At(path) => {
                    let moved = self.attached.iter_mut();
                    let moved = moved.filter(|attached| attached.note == place);
                    moved.for_each(|attached| attached.note = path.clone());
                    self.lent.follow(&place, path);
                }
                Followed::Gone => {
                    self.lent.take_back(&place);
                    self.attached.retain(|attached| attached.note != place);
                    self.lost.push(place);
                }
            }
            has_changed = true;
        }
        if has_changed {
            self.follow_lent(cx);
        }
    }

    fn follow_lent(&mut self, cx: &mut Context<Self>) {
        if let Some(pip) = &mut self.pip {
            pip.follow_lent();
            if !self.items.is_empty() {
                self.keep(cx);
            }
        }
        cx.notify();
    }

    /// Gives Pip the folder that it asked for, or another one, for this conversation. Nothing means
    /// no.
    pub fn answer_request(&mut self, folder: Option<VaultPath>, cx: &mut Context<Self>) {
        let Some(pip) = self.pip.as_mut().filter(|pip| pip.asks_for().is_some()) else {
            return;
        };
        if let Err(error) = pip.answer_request(folder) {
            self.problem = Some(Problem::Failed(sentence(&error)));
            cx.notify();
            return;
        }
        self.items = pip.conversation().items().to_vec();
        self.asks_for = pip.asks_for().map(|folder| folder.to_owned().into());
        if self.asks_for.is_none() && !self.run(None, cx) {
            self.problem = Some(Problem::Paused(
                tr!("Pip can go on with your question.").into(),
            ));
        }
        cx.notify();
    }

    /// Asks with these notes attached. Returns whether it began.
    pub fn ask(&mut self, question: String, notes: Vec<VaultPath>, cx: &mut Context<Self>) -> bool {
        let Some(pip) = &mut self.pip else {
            return false;
        };
        if let Err(error) = pip.attach(notes) {
            self.problem = Some(Problem::Failed(sentence(&error)));
            cx.notify();
            return false;
        }
        self.attached = pip.conversation().attached().to_vec();
        self.run(Some(question), cx)
    }

    /// Goes on after a problem.
    pub fn go_on(&mut self, cx: &mut Context<Self>) {
        self.run(None, cx);
    }

    fn run(&mut self, question: Option<String>, cx: &mut Context<Self>) -> bool {
        let account = PipAccount::of_the_app(cx);
        let Some(choice) = account.read(cx).choice() else {
            return false;
        };
        let Some(mut pip) = self.pip.take() else {
            return false;
        };
        let session = account.read(cx).session();
        if self.session != session {
            pip.change_account();
            self.session = session;
        }
        let stop = Stop::default();
        self.problem = None;
        self.asks_for = None;
        self.lost.clear();
        self.items.extend(question.clone().map(Item::Person));
        self.turn = Some(Turn {
            stop: stop.clone(),
            live: Vec::new(),
            _account: cx.observe(&account, |this, account, cx| {
                if matches!(account.read(cx).state(), AccountState::SignedOut) {
                    this.stop();
                }
            }),
        });
        let (sender, progress) = async_channel::unbounded();
        let (give, given) = async_channel::bounded::<Pip>(1);
        let threads = self.threads.clone();
        let started = on_own_thread("pip", move || {
            let mut pip = given.recv_blocking().ok()?;
            if let Some(question) = question {
                pip.begin(question);
                match threads.keep(pip.conversation()) {
                    Ok(()) => sender.try_send(News::Kept).unwrap_or_default(),
                    Err(error) => log::warn!("a question to Pip could not be kept: {error}"),
                }
            }
            let show = |progress| {
                sender.try_send(News::Progress(progress)).ok();
            };
            let ended = pip.go_on(&choice, &stop, show);
            let kept = threads.keep(pip.conversation());
            Some((pip, ended, kept))
        });
        let done = match started {
            Ok(done) => done,
            Err(error) => {
                self.items = pip.conversation().items().to_vec();
                self.pip = Some(pip);
                self.turn = None;
                self.problem = Some(Problem::Failed(sentence(&error)));
                cx.notify();
                return false;
            }
        };
        // The conversation stays until its turn is over, also when no window shows it any more.
        let (this, keeping) = (cx.entity(), self.keeping.clone());
        cx.spawn(async move |_, cx| {
            keeping.await;
            give.try_send(pip).ok();
            while let Ok(news) = progress.recv().await {
                this.update(cx, |this, cx| match news {
                    News::Kept => {
                        this.chats.update(cx, Chats::refresh).ok();
                    }
                    News::Progress(progress) => this.follow(progress, cx),
                });
            }
            let Ok(Some((pip, ended, kept))) = done.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.finish(pip, ended, cx);
                if let Err(error) = kept {
                    log::error!("a conversation with Pip could not be kept: {error}");
                    this.problem
                        .get_or_insert(Problem::Failed(sentence(&error)));
                }
            });
        })
        .detach();
        cx.notify();
        true
    }

    fn follow(&mut self, progress: Progress, cx: &mut Context<Self>) {
        let Some(turn) = &mut self.turn else {
            return;
        };
        match progress {
            Progress::Text(text) => match turn.live.last_mut() {
                Some(Live::Text(live)) => live.push_str(&text),
                _ => turn.live.push(Live::Text(text)),
            },
            Progress::Again => {
                turn.live.pop_if(|live| matches!(live, Live::Text(_)));
            }
            Progress::Calls(call) => turn.live.push(Live::Call { call, worked: None }),
            Progress::Called { call: id, worked } => {
                let calls = turn.live.iter_mut().rev();
                for live in calls {
                    if let Live::Call {
                        call,
                        worked: state,
                    } = live
                        && call.id == id
                    {
                        *state = Some(worked);
                        break;
                    }
                }
            }
        }
        cx.notify();
    }

    fn finish(&mut self, mut pip: Pip, ended: Result<Ended, TurnError>, cx: &mut Context<Self>) {
        pip.follow_lent();
        let conversation = pip.conversation();
        self.title = conversation.title().into();
        self.items = conversation.items().to_vec();
        self.attached = conversation.attached().to_vec();
        self.asks_for = pip.asks_for().map(|folder| folder.to_owned().into());
        self.pip = Some(pip);
        self.turn = None;
        self.problem = match ended {
            Ok(Ended::Answered | Ended::Asks) => None,
            Ok(Ended::Stopped) => Some(Problem::Paused(tr!("You stopped Pip.").into())),
            Ok(Ended::Paused) => Some(Problem::Paused(
                tr!("Pip used many steps and has no answer yet. Do you want it to go on?").into(),
            )),
            Err(error) => {
                if let TurnError::Model(error) = &error {
                    let account = PipAccount::of_the_app(cx);
                    account.update(cx, |account, cx| account.follow(error, cx));
                }
                let text = sentence(&error);
                Some(match error {
                    TurnError::Model(ModelError::LimitReached(_)) => Problem::LimitReached(text),
                    _ => Problem::Failed(text),
                })
            }
        };
        self.chats.update(cx, Chats::refresh).ok();
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        let Some(pip) = &self.pip else {
            return;
        };
        let (threads, conversation) = (self.threads.clone(), pip.conversation().clone());
        let earlier = self.keeping.clone();
        let kept = cx.background_spawn(async move {
            earlier.await;
            threads.keep(&conversation)
        });
        let keeping = cx.spawn(async move |this, cx| {
            if let Err(error) = kept.await {
                this.update(cx, |this, cx| {
                    this.problem = Some(Problem::Failed(sentence(&error)));
                    cx.notify();
                })
                .ok();
            }
        });
        self.keeping = keeping.shared();
        let keeping = self.keeping.clone();
        cx.background_spawn(keeping).detach();
    }
}
