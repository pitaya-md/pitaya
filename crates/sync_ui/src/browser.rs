use std::{
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

use gpui::{
    App, AppContext, Context, Div, Entity, EventEmitter, Focusable, Global, IntoElement,
    ParentElement, Render, SharedString, Styled, Subscription, Task, Window, div,
};
use language::{Text, tr};
use settings_ui::{SettingsRow, SettingsSection};
use sync_client::{Account, BrowserPage, BrowserSignIn, Client, Error, Result};
use ui::{TextField, TextFieldEvent, rems_from_px};
use workspace::AppLink;

use crate::{
    AccountState, SyncAccount, SyncServices,
    dialog::{self, press, quiet_button},
    form::{button, field, labelled},
    sentence,
};

/// A sign-in that goes on in the browser until this is dropped.
pub(crate) struct BrowserWait {
    sign_in: Arc<BrowserSignIn>,
    is_cancelled: Arc<AtomicBool>,
}

/// The sign-ins that a link of the app may answer.
#[derive(Default)]
struct Waiting(Vec<Weak<BrowserSignIn>>);

impl Global for Waiting {}

/// Gives the answer of `pitaya://sign-in` to the sign-in that it belongs to. Without one it does
/// nothing, because the page can open the same link twice.
pub(crate) fn take_link(link: &AppLink, cx: &mut App) -> bool {
    let (Some(state), Some(code)) = (link.parameter("state"), link.parameter("code")) else {
        return false;
    };
    let mut waiting = cx.default_global::<Waiting>().0.iter();
    if !waiting.any(|sign_in| {
        let sign_in = sign_in.upgrade();
        sign_in.is_some_and(|sign_in| sign_in.take_link(&state, &code))
    }) {
        log::info!("no sign-in waits for the link that came");
    }
    true
}

/// Nothing when the wait was cancelled.
type Answer = Option<Result<Account>>;

impl BrowserWait {
    /// The wait takes as long as the person does, so it has a thread of its own.
    pub fn start(sign_in: BrowserSignIn, cx: &mut App) -> Result<(Self, Task<Answer>)> {
        let sign_in = Arc::new(sign_in);
        let is_cancelled = Arc::new(AtomicBool::new(false));
        let (tell, told) = async_channel::bounded(1);
        let (waiting, cancelled) = (Arc::clone(&sign_in), Arc::clone(&is_cancelled));
        thread::Builder::new()
            .name("browser sign-in".to_owned())
            .spawn(move || {
                let answer = waiting.wait(&cancelled).transpose();
                if tell.try_send(answer).is_err() {
                    log::trace!("nobody waits for the browser any more");
                }
            })
            .map_err(Error::Browser)?;
        let known = &mut cx.default_global::<Waiting>().0;
        known.retain(|sign_in| sign_in.strong_count() > 0);
        known.push(Arc::downgrade(&sign_in));
        let answer = cx.background_spawn(async move { told.recv().await.ok().flatten() });
        let wait = Self {
            sign_in,
            is_cancelled,
        };
        Ok((wait, answer))
    }

    pub fn page(&self) -> &str {
        self.sign_in.page()
    }

    pub fn sign_in(&self) -> Arc<BrowserSignIn> {
        Arc::clone(&self.sign_in)
    }
}

impl Drop for BrowserWait {
    fn drop(&mut self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }
}

/// What the code from the page led to, in words for the person.
pub(crate) fn code_problem(error: &Error) -> SharedString {
    match error {
        Error::SignInExpired => {
            tr!("This code is wrong or no longer counts. Open the page again.").into()
        }
        error => sentence(error),
    }
}

/// Signs in to an account, or makes one, on a page of its server in the browser.
pub struct BrowserSignInView {
    account: Entity<SyncAccount>,
    /// Whether it signs in to one more account of the same server.
    is_another: bool,
    /// The account that gets the session, or nothing for one more.
    target: Option<Entity<SyncAccount>>,
    /// Whether a dialog around it has the title and the margins.
    is_in_dialog: bool,
    wait: Option<BrowserWait>,
    shows_code: bool,
    code: Entity<TextField>,
    is_busy: bool,
    problem: Option<SharedString>,
    /// Ends when the person is back from the browser.
    waiting: Task<()>,
    task: Task<()>,
    _submits: Subscription,
}

/// The account that someone signed in to.
pub struct SignedInTo(pub Entity<SyncAccount>);

impl EventEmitter<SignedInTo> for BrowserSignInView {}

impl BrowserSignInView {
    /// For a page of the settings.
    pub fn of_account(
        account: Entity<SyncAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let code = cx.new(|cx| TextField::new(tr!("Code from the Page"), window, cx));
        let submits = cx.subscribe(&code, |this, _, event, cx| match event {
            TextFieldEvent::Submitted => this.use_code(cx),
            TextFieldEvent::Changed => cx.notify(),
            TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        });
        Self {
            account,
            is_another: false,
            target: None,
            is_in_dialog: false,
            wait: None,
            shows_code: false,
            code,
            is_busy: false,
            problem: None,
            waiting: Task::ready(()),
            task: Task::ready(()),
            _submits: submits,
        }
    }

    pub(crate) fn in_dialog(
        account: Entity<SyncAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            is_in_dialog: true,
            ..Self::of_account(account, window, cx)
        }
    }

    /// Signs in to one more account of the server of `account`.
    pub(crate) fn for_another(
        account: Entity<SyncAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            is_another: true,
            ..Self::in_dialog(account, window, cx)
        }
    }

    pub(crate) fn is_for(&self, account: &Entity<SyncAccount>, is_another: bool) -> bool {
        self.account == *account && self.is_another == is_another
    }

    /// Chooses the account that gets the session. The first one of the server is never left empty,
    /// because the folders that name no person belong to it.
    fn choose_target(&mut self, cx: &mut Context<Self>) -> Client {
        let server = self.account.read(cx).server().clone();
        let first = SyncAccount::on(&server, cx);
        let is_free = *first.read(cx).state() == AccountState::SignedOut;
        self.target = match (is_free, self.is_another) {
            (true, _) => Some(first),
            (false, true) => None,
            (false, false) => Some(self.account.clone()),
        };
        match &self.target {
            Some(target) => target.read(cx).client().clone(),
            None => SyncAccount::client_for_new(&server, cx),
        }
    }

    /// Asks the server for its page and opens it.
    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel(cx);
        self.is_busy = true;
        let client = self.choose_target(cx);
        let started = cx.background_spawn(async move {
            let server = client.capabilities()?;
            if !server.browser_sign_in {
                return Err(Error::ServerTooOld);
            }
            client.sign_in_with_browser(match server.is_unclaimed {
                true => BrowserPage::Register,
                false => BrowserPage::SignIn,
            })
        });
        self.task = cx.spawn_in(window, async move |this, cx| {
            let started = started.await;
            this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                let wait = started.and_then(|sign_in| BrowserWait::start(sign_in, cx));
                match wait {
                    Ok((wait, answer)) => this.follow(wait, answer, window, cx),
                    Err(error) => this.problem = Some(sentence(&error)),
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn follow(
        &mut self,
        wait: BrowserWait,
        answer: Task<Answer>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        cx.open_url(wait.page());
        self.wait = Some(wait);
        self.waiting = cx.spawn_in(window, async move |this, cx| {
            let Some(answer) = answer.await else {
                return;
            };
            this.update_in(cx, |this, window, cx| {
                match answer {
                    Ok(account) => {
                        window.activate_window();
                        this.finish(&account, cx);
                    }
                    Err(error) => {
                        this.wait = None;
                        this.problem = Some(sentence(&error));
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn finish(&mut self, account: &Account, cx: &mut Context<Self>) {
        self.wait = None;
        self.shows_code = false;
        let account = match self.target.take() {
            Some(target) => {
                target.update(cx, SyncAccount::reload);
                target
            }
            None => {
                let server = self.account.read(cx).server().clone();
                SyncAccount::follow_new(&server, account, cx)
            }
        };
        cx.emit(SignedInTo(account));
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        self.wait = None;
        self.waiting = Task::ready(());
        self.task = Task::ready(());
        self.is_busy = false;
        self.shows_code = false;
        self.problem = None;
        self.code.update(cx, |code, cx| code.set_text("", cx));
        cx.notify();
    }

    fn use_code(&mut self, cx: &mut Context<Self>) {
        let code = self.code.read(cx).text(cx);
        let Some(wait) = self.wait.as_ref().filter(|_| !self.is_busy) else {
            return;
        };
        if code.trim().is_empty() {
            return;
        }
        let sign_in = wait.sign_in();
        self.is_busy = true;
        self.problem = None;
        let answer = cx.background_spawn(async move { sign_in.finish_with(&code) });
        self.task = cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.is_busy = false;
                match answer {
                    Ok(account) => this.finish(&account, cx),
                    Err(error) => this.problem = Some(code_problem(&error)),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn text(&self, cx: &App) -> String {
        if self.wait.is_none() {
            return tr!(
                "You sign in or create an account on a page in your browser. Pitaya goes on by \
                 itself after that."
            )
            .to_string();
        }
        let server = self.account.read(cx).server();
        match cx.global::<SyncServices>().official.as_ref() == Some(server) {
            true => tr!("Go on in the browser. Pitaya waits here until you are done.").to_string(),
            false => tr!(
                "Go on in the browser, and check that it shows {server}. Pitaya waits here until \
                 you are done."
            ),
        }
    }

    fn actions(&self, cx: &Context<Self>) -> Vec<Div> {
        if self.wait.is_none() {
            let label = match self.is_busy {
                true => tr!("Opening the Page…"),
                false => tr!("Continue in Browser"),
            };
            let begin = button(
                "sync.sign-in",
                label,
                true,
                self.is_busy,
                press(cx, Self::begin),
            );
            return vec![begin];
        }
        let cancel = press(cx, |this, _, cx| this.cancel(cx));
        let again = press(cx, Self::begin);
        let mut actions = vec![
            quiet_button("sync.browser-cancel", tr!("Cancel"), false, cancel),
            quiet_button("sync.browser-again", tr!("Open Page Again"), false, again),
        ];
        if self.shows_code {
            let is_empty = self.code.read(cx).text(cx).trim().is_empty();
            let use_code = press(cx, |this, _, cx| this.use_code(cx));
            let is_disabled = self.is_busy || is_empty;
            actions.push(button(
                "sync.use-code",
                tr!("Continue"),
                true,
                is_disabled,
                use_code,
            ));
        } else {
            let show = press(cx, |this, window, cx| {
                this.shows_code = true;
                window.focus(&this.code.focus_handle(cx), cx);
                cx.notify();
            });
            actions.push(button(
                "sync.has-code",
                tr!("Enter Code…"),
                false,
                false,
                show,
            ));
        }
        actions
    }
}

impl Render for BrowserSignInView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        const CODE: Text = tr!("Code from the Page");
        let text = self.text(cx);
        let actions = self.actions(cx);
        let shows_code = self.wait.is_some() && self.shows_code;
        if !self.is_in_dialog {
            let title = match self.wait {
                Some(_) => tr!("Continue in the Browser"),
                None => tr!("Sign In"),
            };
            let code = shows_code.then(|| field("sync.code-from-page", CODE, self.code.clone()));
            let section = SettingsSection::untitled()
                .child(SettingsRow::new("sync.sign-in-row", title).description(text))
                .children(code)
                .child(
                    SettingsRow::new("sync.sign-in-actions", "")
                        .problem(self.problem.clone())
                        .children(actions),
                );
            return div().child(section);
        }
        let code = shows_code.then(|| labelled("sync.code-from-page", CODE, self.code.clone()));
        let problem = self.problem.clone().map(|text| dialog::problem(text, cx));
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(16.))
            .child(dialog::note(text, cx))
            .children(code)
            .children(problem)
            .child(dialog::buttons(actions))
    }
}
