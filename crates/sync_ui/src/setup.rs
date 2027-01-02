use std::mem;

use gpui::{
    App, AppContext, Context, DismissEvent, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, WeakEntity, Window, div, px,
};
use language::tr;
use onboarding::pieces::caution;
use settings_ui::open_dialog;
use sync_client::ServerUrl;
use sync_engine::link::Server;
use ui::{
    Icon, IconName, Label, ProgressBar, Spinner, TextField, TextFieldEvent, ThemeContext, Tone,
    rems_from_px,
};

use crate::{
    AccountState, BrowserSignInView, SyncAccount, SyncServices, VaultSync,
    account_choice::{account_choice, signed_in_beside},
    browser::SignedInTo,
    dialog::{self, quiet_button},
    form::{button, labelled},
    sentence,
    start::server_problem,
    unlock::open_keys,
    vault_choice::VaultChoice,
};

const WIDTH: f32 = 400.;

/// What the dialog is open for. It ends as soon as this is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Goal {
    SignIn,
    TurnOn,
}

/// What is missing. The first of them shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Server,
    Account,
    Vault,
    Progress,
}

/// Takes a person from a folder that does not sync to one that does, one question after the other.
pub(crate) struct SyncSetup {
    /// A strong handle would keep the vault open.
    sync: WeakEntity<VaultSync>,
    goal: Goal,
    step: Option<Step>,
    sign_in: Option<(Entity<BrowserSignInView>, Subscription)>,
    /// Whether the person signs in to one more account of the server.
    is_adding_account: bool,
    choice: Option<(Entity<VaultChoice>, Subscription)>,
    address: Entity<TextField>,
    is_naming_server: bool,
    /// Runs while the server that the person named is asked.
    checking_server: Option<Task<()>>,
    /// Runs while the password of a private vault is asked.
    opening_keys: Option<Task<()>>,
    problem: Option<SharedString>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DismissEvent> for SyncSetup {}

impl Focusable for SyncSetup {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.step {
            Some(Step::Server) => self.address.focus_handle(cx),
            _ => self.focus.clone(),
        }
    }
}

impl SyncSetup {
    pub fn open(goal: Goal, sync: &Entity<VaultSync>, window: &mut Window, cx: &mut App) {
        Self::show(goal, sync, false, window, cx);
    }

    /// Asks for another server first.
    pub fn open_at_server(sync: &Entity<VaultSync>, window: &mut Window, cx: &mut App) {
        Self::show(Goal::TurnOn, sync, true, window, cx);
    }

    fn show(
        goal: Goal,
        sync: &Entity<VaultSync>,
        is_naming_server: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let dialog = cx.new(|cx| {
            let mut this = Self::new(goal, sync, window, cx);
            this.is_naming_server = is_naming_server;
            this.follow(window, cx);
            this
        });
        let label = match goal {
            Goal::SignIn => tr!("Sign In"),
            Goal::TurnOn => tr!("Turn On Sync"),
        };
        open_dialog(label, dialog, window, cx);
    }

    fn new(
        goal: Goal,
        sync: &Entity<VaultSync>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let weak = sync.downgrade();
        let address = cx.new(|cx| {
            TextField::new(tr!("Server Address"), window, cx)
                .placeholder("https://sync.example.com")
        });
        let subscriptions = vec![
            cx.subscribe(&address, |this, _, event, cx| {
                if *event == TextFieldEvent::Submitted {
                    this.use_server(cx);
                }
                cx.notify();
            }),
            cx.observe_in(sync, window, |this, _, window, cx| this.follow(window, cx)),
            cx.observe_release(sync, |_, _, cx| cx.emit(DismissEvent)),
        ];
        Self {
            sync: weak,
            goal,
            step: None,
            sign_in: None,
            is_adding_account: false,
            choice: None,
            address,
            is_naming_server: false,
            checking_server: None,
            opening_keys: None,
            problem: None,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        }
    }

    fn account(&self, cx: &App) -> Option<Entity<SyncAccount>> {
        self.sync.upgrade()?.read(cx).account().cloned()
    }

    /// Nothing while the keychain is asked, or when the goal is reached.
    fn next_step(&self, cx: &App) -> Option<Step> {
        if self.is_naming_server {
            return Some(Step::Server);
        }
        let sync = self.sync.upgrade()?;
        let sync = sync.read(cx);
        sync.link()?;
        let Some(account) = sync.account() else {
            return Some(Step::Server);
        };
        let account = account.read(cx);
        match account.state() {
            AccountState::Unknown | AccountState::Failed(_) => None,
            _ if self.is_adding_account => Some(Step::Account),
            AccountState::SignedOut => Some(Step::Account),
            AccountState::SignedIn(_) if self.goal == Goal::SignIn => None,
            AccountState::SignedIn(_) if sync.is_linked() => Some(Step::Progress),
            AccountState::SignedIn(_) => Some(Step::Vault),
        }
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let account = self.account(cx);
        if let Some(account) = &account {
            account.update(cx, SyncAccount::load);
        }
        let step = self.next_step(cx);
        if step == Some(Step::Vault) {
            if self.choice.is_none() {
                self.choose_vault(window, cx);
            }
        } else {
            self.choice = None;
        }
        self.follow_server(
            account.as_ref().filter(|_| step == Some(Step::Account)),
            window,
            cx,
        );
        if step != self.step {
            self.step = step;
            self.problem = None;
            let focus = self.focus_handle(cx);
            window.focus(&focus, cx);
        }
        let is_signed_in = account.is_some_and(|account| account.read(cx).signed_in().is_some());
        if step.is_none() && is_signed_in && self.goal == Goal::SignIn {
            self.finish_sign_in(window, cx);
        }
    }

    /// Asks for the password too when the vault of the folder needs it.
    fn finish_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(sync) = self.sync.upgrade() else {
            return;
        };
        let sync = sync.read(cx);
        if self.opening_keys.is_some() || sync.is_opening() {
            return;
        }
        let account = sync.account().filter(|_| sync.needs_password()).cloned();
        let Some(account) = account else {
            return cx.emit(DismissEvent);
        };
        let keys = open_keys(&account, window, cx);
        self.opening_keys = Some(cx.spawn(async move |this, cx| {
            keys.await;
            this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
        }));
    }

    /// A page of one server says nothing about the next one.
    fn follow_server(
        &mut self,
        account: Option<&Entity<SyncAccount>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_another = self.is_adding_account;
        let is_shown = match (&self.sign_in, account) {
            (Some((shown, _)), Some(account)) => shown.read(cx).is_for(account, is_another),
            (None, None) => true,
            _ => false,
        };
        if is_shown {
            return;
        }
        self.sign_in = account.map(|account| {
            let account = account.clone();
            let sign_in = cx.new(|cx| match is_another {
                true => BrowserSignInView::for_another(account, window, cx),
                false => BrowserSignInView::in_dialog(account, window, cx),
            });
            let signed_in = cx.subscribe_in(
                &sign_in,
                window,
                |this, _, SignedInTo(account), window, cx| {
                    if mem::take(&mut this.is_adding_account) {
                        this.use_account(account, window, cx);
                    }
                },
            );
            (sign_in, signed_in)
        });
    }

    fn use_account(
        &mut self,
        account: &Entity<SyncAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choice = None;
        if let Some(sync) = self.sync.upgrade() {
            sync.update(cx, |sync, cx| sync.choose_account(account, cx));
        }
        self.follow(window, cx);
    }

    fn choose_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.sync.upgrade().map(|sync| sync.read(cx).vault_name()) else {
            return;
        };
        let sync = self.sync.clone();
        let choice = cx.new(|cx| VaultChoice::new(sync, &name, window, cx));
        let dismiss = cx.subscribe(&choice, |_, _, _: &DismissEvent, cx| cx.emit(DismissEvent));
        self.choice = Some((choice, dismiss));
    }

    fn use_server(&mut self, cx: &mut Context<Self>) {
        if self.checking_server.is_some() {
            return;
        }
        self.problem = None;
        match self.address.read(cx).text(cx).trim().parse() {
            Ok(address) => self.check_server(address, cx),
            Err(error) => self.problem = Some(sentence(&error)),
        }
        cx.notify();
    }

    /// Takes the server only when it answers, so that a wrong address does not show up later as a
    /// problem with the account.
    fn check_server(&mut self, address: ServerUrl, cx: &mut Context<Self>) {
        let answer = SyncAccount::on(&address, cx).read(cx).check_server(cx);
        self.checking_server = Some(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.checking_server = None;
                match answer {
                    Ok(()) => this.choose_server(Server::SelfHosted(address), cx),
                    Err(error) => this.problem = Some(server_problem(&address, &error)),
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn choose_server(&mut self, server: Server, cx: &mut Context<Self>) {
        self.is_naming_server = false;
        self.checking_server = None;
        self.choice = None;
        if let Some(sync) = self.sync.upgrade() {
            sync.update(cx, |sync, cx| sync.choose_server(server, cx));
        }
    }

    fn name_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_naming_server = true;
        self.follow(window, cx);
    }

    fn press(
        cx: &Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl Fn(&mut Window, &mut App) + 'static {
        let this = cx.weak_entity();
        move |window, cx| {
            this.update(cx, |this, cx| act(this, window, cx)).ok();
        }
    }

    fn close(cx: &Context<Self>) -> impl Fn(&mut Window, &mut App) + 'static {
        Self::press(cx, |_, _, cx| cx.emit(DismissEvent))
    }

    fn problem(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let problem = self.problem.clone()?;
        Some(dialog::problem(problem, cx))
    }

    fn server_step(&self, sync: &VaultSync, cx: &Context<Self>) -> Div {
        let is_official = sync
            .link()
            .is_none_or(|link| link.server == Server::Official);
        let is_checking = self.checking_server.is_some();
        let has_official = cx.global::<SyncServices>().official.is_some();
        let back = has_official.then(|| {
            let label = match is_official {
                true => tr!("Back"),
                false => tr!("Use Pitaya Cloud"),
            };
            let back = Self::press(cx, |this, window, cx| {
                this.choose_server(Server::Official, cx);
                this.follow(window, cx);
            });
            quiet_button("sync.official-server", label, false, back)
        });
        let text = self.address.read(cx).text(cx);
        let is_open = text.trim().to_lowercase().starts_with("http://");
        let connect = button(
            "sync.use-server",
            if is_checking {
                tr!("Connecting…")
            } else {
                tr!("Connect")
            },
            true,
            is_checking || text.trim().is_empty(),
            Self::press(cx, |this, _, cx| this.use_server(cx)),
        );
        dialog::body(WIDTH)
            .child(dialog::header(tr!("Which Server Do You Use?"), cx))
            .child(labelled(
                "sync.server-address",
                tr!("Address"),
                self.address.clone(),
            ))
            .children(is_open.then(|| {
                caution(
                    tr!("Without https, use it only on a network that you trust."),
                    cx,
                )
                .max_w_full()
                .mt_0()
            }))
            .children(self.problem(cx))
            .child(dialog::note(
                tr!("You then sign in with your account on that server."),
                cx,
            ))
            .child(dialog::buttons(back.into_iter().chain([connect])))
    }

    fn account_step(&self, sync: &VaultSync, cx: &Context<Self>) -> Div {
        dialog::body(WIDTH)
            .child(dialog::header(
                match self.is_adding_account {
                    true => tr!("Add Account"),
                    false => tr!("Sign In"),
                },
                cx,
            ))
            .child(Self::server_row(sync, cx))
            .children(Self::other_person(sync, cx).map(|text| dialog::note(text, cx)))
            .children(self.sign_in.as_ref().map(|(sign_in, _)| sign_in.clone()))
    }

    /// Why another account that is signed in does not help this vault.
    fn other_person(sync: &VaultSync, cx: &App) -> Option<String> {
        let account = sync.account().filter(|_| sync.is_linked())?;
        let signed_in = signed_in_beside(account, cx);
        let other = signed_in.first()?.read(cx).email()?.to_owned();
        Some(match account.read(cx).email() {
            Some(own) => tr!("This vault syncs with {own}, not with {other}."),
            None => tr!("This vault syncs with another account than {other}."),
        })
    }

    /// Which account gets the vault, and a way to one more.
    fn account_row(sync: &VaultSync, cx: &Context<Self>) -> Option<Div> {
        let account = sync.account()?;
        let this = cx.weak_entity();
        let choose = move |account: &Entity<SyncAccount>, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.use_account(account, window, cx))
                .ok();
        };
        let accounts = signed_in_beside(account, cx);
        let choice = account_choice(
            "sync.with-account",
            tr!("Account"),
            accounts,
            account,
            choose,
            cx,
        );
        let email = account.read(cx).email().unwrap_or_default().to_owned();
        let inset = -cx.theme().metrics.scaled(px(14.));
        let add = Self::press(cx, |this, window, cx| {
            this.is_adding_account = true;
            this.follow(window, cx);
        });
        let shown = match choice {
            Some(choice) => div().flex().child(choice),
            None => div().child(Label::new(email).tone(Tone::Secondary)),
        };
        let row = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(Icon::new(IconName::User))
            .child(shown.flex_1().min_w_0())
            .child(quiet_button("sync.other-account", tr!("Other Account…"), false, add).mr(inset));
        Some(row)
    }

    fn server_row(sync: &VaultSync, cx: &Context<Self>) -> Div {
        let icon = match sync.link().map(|link| &link.server) {
            Some(Server::SelfHosted(_)) => IconName::Server,
            _ => IconName::Cloud,
        };
        let change = (!sync.is_linked()).then(|| {
            let change = Self::press(cx, Self::name_server);
            let inset = -cx.theme().metrics.scaled(px(14.));
            quiet_button("sync.change-server", tr!("Change…"), false, change).mr(inset)
        });
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(Icon::new(icon))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(server_name(sync)).tone(Tone::Secondary)),
            )
            .children(change)
    }

    fn vault_step(&self, sync: &VaultSync, cx: &Context<Self>) -> Div {
        dialog::body(WIDTH)
            .child(dialog::header(
                tr!("Sync {vault_name}", vault_name = sync.vault_name()),
                cx,
            ))
            .children(Self::account_row(sync, cx))
            .children(self.choice.as_ref().map(|(choice, _)| choice.clone()))
    }

    fn progress_step(sync: &VaultSync, cx: &Context<Self>) -> Div {
        let dialog = dialog::body(WIDTH).debug_selector(|| "sync.setup-progress".to_owned());
        let summary = sync.summary();
        let close = |label| {
            dialog::buttons([button(
                "sync.setup-close",
                label,
                true,
                false,
                Self::close(cx),
            )])
        };
        let Some(summary) = summary else {
            return dialog;
        };
        if sync.has_every_file() {
            return dialog
                .child(dialog::header(tr!("Everything Is Synced"), cx))
                .child(dialog::note(
                    tr!(
                        "Sign in with this account on your other devices to open {vault_name} \
                         there.",
                        vault_name = sync.vault_name()
                    ),
                    cx,
                ))
                .child(close(tr!("Done")));
        }
        if !summary.is_working {
            let detail = summary.detail.or(summary.hint);
            let detail = detail.unwrap_or_else(|| {
                tr!(
                    "Your notes are safe on this computer. Sync goes on by itself as soon as it \
                     can."
                )
                .into()
            });
            let again = Self::press(cx, |this, _, cx| {
                if let Some(sync) = this.sync.upgrade() {
                    sync.update(cx, VaultSync::sync_now);
                }
            });
            return dialog
                .child(dialog::header(summary.text, cx))
                .child(dialog::note(detail, cx))
                .child(dialog::buttons([
                    quiet_button("sync.setup-again", tr!("Try Now"), false, again),
                    button(
                        "sync.setup-close",
                        tr!("Keep Writing"),
                        true,
                        false,
                        Self::close(cx),
                    ),
                ]));
        }
        let progress = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(match summary.progress {
                Some(share) => ProgressBar::new("sync.progress", summary.text.clone(), share)
                    .into_any_element(),
                None => Spinner::new("sync.working", summary.text.clone()).into_any_element(),
            })
            .child(Label::new(summary.text).tone(Tone::Secondary));
        dialog
            .child(dialog::header(
                tr!("Syncing {vault_name}", vault_name = sync.vault_name()),
                cx,
            ))
            .child(progress)
            .child(dialog::note(
                tr!("You can go on writing. Sync goes on when you close this window."),
                cx,
            ))
            .child(close(tr!("Keep Writing")))
    }

    /// While the keychain is asked, or when it does not answer.
    fn waiting(account: Option<&Entity<SyncAccount>>, cx: &Context<Self>) -> Div {
        let dialog = dialog::body(WIDTH).child(dialog::header(tr!("Pitaya Account"), cx));
        let failed = account.and_then(|account| match account.read(cx).state() {
            AccountState::Failed(problem) => Some((account.clone(), problem.clone())),
            _ => None,
        });
        let Some((account, problem)) = failed else {
            return dialog.child(div().flex().justify_center().py(rems_from_px(16.)).child(
                Spinner::new("sync.account-wait", tr!("Loading the account")),
            ));
        };
        let again = move |_: &mut Window, cx: &mut App| account.update(cx, SyncAccount::reload);
        dialog
            .child(dialog::problem(problem, cx))
            .child(dialog::buttons([button(
                "sync.account-again",
                tr!("Try Again"),
                true,
                false,
                again,
            )]))
    }
}

pub(crate) fn server_name(sync: &VaultSync) -> SharedString {
    let server = sync.link().map(|link| name_of_server(&link.server));
    server.unwrap_or_default()
}

pub(crate) fn name_of_server(server: &Server) -> SharedString {
    match server {
        Server::SelfHosted(address) => address.as_str().to_owned().into(),
        Server::Official => "Pitaya Cloud".into(),
    }
}

impl Render for SyncSetup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(sync) = self.sync.upgrade() else {
            return dialog::body(WIDTH).child(dialog::header(tr!("Sync"), cx));
        };
        let sync = sync.read(cx);
        let account = sync.account();
        let content = match (self.step, account) {
            (Some(Step::Server), _) => self.server_step(sync, cx),
            (Some(Step::Account), _) => self.account_step(sync, cx),
            (Some(Step::Vault), _) => self.vault_step(sync, cx),
            (Some(Step::Progress), _) => Self::progress_step(sync, cx),
            (None, _) => Self::waiting(account, cx),
        };
        div()
            .track_focus(&self.focus)
            .debug_selector(|| "sync.setup".to_owned())
            .child(content)
    }
}
