use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use gpui::{App, AppContext, AsyncApp, Context, Entity, Global, SharedString, Task, WeakEntity};
use jiff::Timestamp;
use language::tr;
use settings_ui::DeviceConfig;
use updates::{Obstacle, Ready, Update, UpdateError, Updates, Version, WebError};

/// The first check does not compete with the start of the app.
const FIRST_CHECK: Duration = Duration::from_secs(10);
/// How often to see whether a check is due. A timer stands still while the computer sleeps.
const LOOK_AGAIN: Duration = Duration::from_secs(10 * 60);
const BETWEEN_CHECKS: Duration = Duration::from_secs(6 * 60 * 60);
const BETWEEN_FRAMES: Duration = Duration::from_millis(250);

/// Follows the versions of the app, one for all windows.
pub struct Updater {
    updates: Arc<Updates>,
    state: State,
    checked: Option<Timestamp>,
    /// The version that did not install the last time, and why. It does not try again by itself.
    failure: Option<(Version, SharedString)>,
    /// The person asked for the check that is on, or was the last one.
    is_by_hand: bool,
    /// The person has not seen yet that something went wrong. A check that starts by itself fails in
    /// silence, because the next one comes soon.
    has_new_problem: bool,
    /// The person has not heard yet of the version that was found.
    has_offer: bool,
    /// The person pressed Restart, so the app starts again after it ends.
    reopens: bool,
    /// The notes of this version, when it runs for the first time after an update.
    notes: Option<SharedString>,
    is_first_start: bool,
    checking: Task<()>,
    _schedule: Task<()>,
}

pub enum State {
    NotChecked,
    Checking,
    UpToDate,
    /// A person has to install it, for the reason that is there.
    Available(Update, Obstacle),
    Downloading {
        update: Update,
        done: Arc<AtomicU64>,
        size: Arc<AtomicU64>,
        _refresh: Task<()>,
    },
    Ready(Update, Ready),
    Failed(SharedString),
}

impl State {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Checking | Self::Downloading { .. })
    }

    /// How much of a download is there, from 0 to 100.
    pub(crate) fn percent(&self) -> Option<u64> {
        let Self::Downloading { done, size, .. } = self else {
            return None;
        };
        let size = size.load(Ordering::Relaxed).max(1);
        Some((done.load(Ordering::Relaxed) * 100 / size).min(100))
    }

    pub fn update(&self) -> Option<&Update> {
        match self {
            Self::Available(update, _)
            | Self::Downloading { update, .. }
            | Self::Ready(update, _) => Some(update),
            Self::NotChecked | Self::Checking | Self::UpToDate | Self::Failed(_) => None,
        }
    }
}

struct Shared(Entity<Updater>);

impl Global for Shared {}

impl Updater {
    pub(crate) fn start(updates: Updates, cx: &mut App) {
        let updates = Arc::new(updates);
        let this = cx.new(|cx| Self {
            _schedule: cx.spawn({
                let updates = updates.clone();
                async move |this, cx| follow_schedule(this, updates, cx).await
            }),
            updates,
            state: State::NotChecked,
            checked: None,
            failure: None,
            is_by_hand: false,
            has_new_problem: false,
            has_offer: false,
            reopens: false,
            notes: None,
            is_first_start: false,
            checking: Task::ready(()),
        });
        let settings = DeviceConfig::store(cx).clone();
        this.update(cx, |_, cx| {
            cx.observe(&settings, |_, _, cx| cx.notify()).detach();
        });
        cx.set_global(Shared(this.clone()));
        cx.on_app_quit(move |cx| {
            this.update(cx, |this, cx| this.install(cx));
            async {}
        })
        .detach();
    }

    pub fn of(cx: &App) -> Entity<Self> {
        cx.global::<Shared>().0.clone()
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn current(&self) -> &Version {
        self.updates.current()
    }

    pub(crate) fn checked(&self) -> Option<Timestamp> {
        self.checked
    }

    /// The version that did not install the last time and why, until a later one takes its place.
    pub(crate) fn failure(&self) -> Option<&(Version, SharedString)> {
        let found = self.state.update().map(|update| &update.version);
        let failure = self.failure.as_ref();
        failure.filter(|(version, _)| found.is_none_or(|found| found == version))
    }

    pub(crate) fn installs_on_quit(&self, cx: &App) -> bool {
        DeviceConfig::get(cx).updates.install_on_quit && self.failure().is_none()
    }

    pub(crate) fn set_installs_on_quit(installs: bool, cx: &mut App) {
        let settings = DeviceConfig::store(cx).clone();
        settings.update(cx, |settings, cx| {
            settings.update(move |all| all.updates.install_on_quit = installs, cx);
        });
    }

    /// The version that is new to the person, and what is new in it.
    pub(crate) fn news(&self) -> Option<(&Version, SharedString)> {
        let found = self.state.update();
        let found = found.map(|update| (&update.version, update.notes.clone().into()));
        found.or_else(|| Some((self.updates.current(), self.notes.clone()?)))
    }

    /// What is new in this version, when it came as an update and runs for the first time.
    pub(crate) fn own_notes(&self) -> Option<&SharedString> {
        self.notes.as_ref().filter(|notes| !notes.trim().is_empty())
    }

    /// Whether this version came as an update and runs for the first time. Says so only once.
    pub(crate) fn take_first_start(&mut self, _: &mut Context<Self>) -> bool {
        std::mem::take(&mut self.is_first_start)
    }

    /// Returns once for each version whether to tell the person that it can be installed.
    pub(crate) fn take_offer(&mut self, _: &mut Context<Self>) -> bool {
        let is_there = matches!(self.state, State::Ready(..) | State::Available(..));
        is_there && std::mem::take(&mut self.has_offer)
    }

    pub(crate) fn is_by_hand(&self) -> bool {
        self.is_by_hand
    }

    /// What went wrong, until the person has seen it.
    pub(crate) fn new_problem(&self) -> Option<SharedString> {
        if !self.has_new_problem {
            return None;
        }
        match &self.state {
            State::Failed(problem) => Some(problem.clone()),
            _ => self.failure_text(),
        }
    }

    pub(crate) fn failure_text(&self) -> Option<SharedString> {
        let (version, problem) = self.failure()?;
        Some(tr!("Pitaya {version} could not be installed: {problem}").into())
    }

    pub(crate) fn dismiss_problem(&mut self, cx: &mut Context<Self>) {
        self.has_new_problem = false;
        cx.notify();
    }

    /// Looks for a new version, and downloads it when it can be installed.
    pub fn check(&mut self, cx: &mut Context<Self>) {
        self.is_by_hand = true;
        self.has_new_problem = false;
        cx.notify();
        self.start_check(cx);
    }

    fn start_check(&mut self, cx: &mut Context<Self>) {
        if self.state.is_busy() || matches!(self.state, State::Ready(..)) {
            return;
        }
        self.set_state(State::Checking, cx);
        let channel = DeviceConfig::get(cx).updates.channel;
        let updates = self.updates.clone();
        self.checking = cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move {
                let Some(update) = updates.check(channel)? else {
                    return Ok(None);
                };
                let obstacle = updates.obstacle(&update);
                let is_new = obstacle.is_some() && is_new(&updates, &update);
                Ok(Some((obstacle, update, is_new)))
            });
            let found: Result<_, UpdateError> = found.await;
            this.update(cx, |this, cx| {
                this.checked = Some(Timestamp::now());
                match found {
                    Ok(None) => this.set_state(State::UpToDate, cx),
                    Ok(Some((Some(obstacle), update, is_new))) => {
                        this.has_offer |= is_new;
                        this.set_state(State::Available(update, obstacle), cx);
                    }
                    Ok(Some((None, update, _))) => this.download(update, cx),
                    Err(error) => this.fail(&error, cx),
                }
            })
            .ok();
        });
    }

    fn download(&mut self, update: Update, cx: &mut Context<Self>) {
        let (done, size) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let refresh = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(BETWEEN_FRAMES).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let state = State::Downloading {
            update: update.clone(),
            done: done.clone(),
            size: size.clone(),
            _refresh: refresh,
        };
        self.set_state(state, cx);
        let updates = self.updates.clone();
        self.checking = cx.spawn(async move |this, cx| {
            let prepared = cx.background_spawn(async move {
                let progress = |bytes, all| {
                    done.store(bytes, Ordering::Relaxed);
                    size.store(all, Ordering::Relaxed);
                };
                let ready = updates.prepare(&update, progress)?;
                let is_new = is_new(&updates, &update);
                Ok((update, ready, is_new))
            });
            let prepared: Result<_, UpdateError> = prepared.await;
            this.update(cx, |this, cx| match prepared {
                Ok((update, ready, is_new)) => {
                    this.has_offer |= is_new;
                    this.set_state(State::Ready(update, ready), cx);
                }
                Err(error) => this.fail(&error, cx),
            })
            .ok();
        });
    }

    fn fail(&mut self, error: &UpdateError, cx: &mut Context<Self>) {
        log::warn!("no update: {error}");
        self.has_new_problem |= self.is_by_hand;
        self.set_state(State::Failed(explain(error)), cx);
    }

    fn set_state(&mut self, state: State, cx: &mut Context<Self>) {
        self.state = state;
        cx.notify();
    }

    /// Ends the app as Quit does, and starts the new version.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.reopens, true) {
            return;
        }
        cx.spawn(async move |this, cx| {
            if !cx.update(workspace::quit).await {
                this.update(cx, |this, _| this.reopens = false).ok();
            }
        })
        .detach();
    }

    /// Runs after the workspace has written what was left of the notes, because `workspace::init`
    /// asked to know about the end of the app first.
    fn install(&mut self, cx: &App) {
        if !self.installs_on_quit(cx) && !self.reopens {
            return;
        }
        if let State::Ready(update, ready) = std::mem::replace(&mut self.state, State::NotChecked)
            && let Err(error) = ready.install(self.reopens)
        {
            log::error!("could not install {}: {error}", update.version);
        }
    }

    fn is_due(&self, cx: &App) -> bool {
        let is_old = self.checked.is_none_or(|checked| {
            let age = Timestamp::now().duration_since(checked).unsigned_abs();
            age >= BETWEEN_CHECKS
        });
        is_old && DeviceConfig::get(cx).updates.auto_check
    }
}

/// Tells of a version again when it cannot be known whether the person heard of it.
fn is_new(updates: &Updates, update: &Update) -> bool {
    updates
        .take_announcement(&update.version)
        .unwrap_or_else(|error| {
            log::warn!("a version may be announced twice: {error}");
            true
        })
}

/// The log has the address and the words of the system.
fn explain(error: &UpdateError) -> SharedString {
    match error {
        UpdateError::Web(WebError::Failed(..)) => {
            tr!("GitHub cannot be reached. Look at your connection and try again.").into()
        }
        UpdateError::Web(WebError::Status(_, status)) => {
            tr!("GitHub answered with the error {status}. Try again later.").into()
        }
        error => error.to_string().into(),
    }
}

async fn follow_schedule(this: WeakEntity<Updater>, updates: Arc<Updates>, cx: &mut AsyncApp) {
    let start = cx.background_spawn(async move { updates.start() }).await;
    let started = this.update(cx, |this, cx| {
        this.is_first_start = start.notes.is_some();
        this.notes = start.notes.map(Into::into);
        this.failure = start
            .failure
            .map(|(version, problem)| (version, problem.into()));
        this.has_new_problem = this.failure.is_some();
        cx.notify();
    });
    if started.is_err() {
        return;
    }
    let mut wait = FIRST_CHECK;
    loop {
        cx.background_executor().timer(wait).await;
        wait = LOOK_AGAIN;
        let checked = this.update(cx, |this, cx| {
            if this.is_due(cx) {
                this.is_by_hand = false;
                this.start_check(cx);
            }
        });
        if checked.is_err() {
            return;
        }
    }
}
