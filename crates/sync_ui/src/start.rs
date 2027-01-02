//! The screens of the first page about an account: signing in, the keys, the vaults of the account
//! and their way to this computer.

mod arrival;
mod invitation;
mod screens;

use std::{path::PathBuf, time::Duration};

use gpui::{
    App, AppContext, Context, Entity, Focusable, PathPromptOptions, SharedString, Subscription,
    Task, Window,
};
use language::tr;
use onboarding::{AccountScreens, Accounts, Door, Start, motion::Step, usual_place};
use secrets::Secret;
use sync::{
    Role,
    wire::{Capabilities, EncryptionMode, RemoteVault, VaultInvite, WireError},
};
use sync_client::{Account, BrowserPage, Client, Error, ServerUrl, TransportError, VaultKeyAccess};
use sync_engine::link::LinkError;
use ui::{PasswordField, TextField, TextFieldEvent};
use workspace::AppStore;

use crate::{
    AccountState, SyncAccount, SyncServices,
    account_vaults::{DownloadError, LinkedFolders, folders_here, name_of},
    browser::{BrowserWait, code_problem},
    invitations::unconfirmed_email,
    links::{Invite, WaitingInvite},
    new_vault::{keep_out_of_account, put_in_account},
    sentence,
    services::server_at,
    unlock::{KEY_FIELD, WRONG_KEY},
};
use arrival::{Arrival, free_folder};
use invitation::{Invited, Refusal};
pub(crate) use screens::{contents, facts, people};

const LOOK_AGAIN: Duration = Duration::from_secs(15);

pub(crate) fn register(cx: &mut App) {
    Accounts::set(
        |door, start, window, cx| {
            cx.new(|cx| AccountStart::new(door, start, window, cx))
                .into()
        },
        cx,
    );
}

pub(crate) struct AccountStart {
    start: Start,
    stage: Stage,
    step: Step,
    /// Whether the browser led to the screen that shows.
    is_from_browser: bool,
    /// How often what the person typed was wrong.
    refusals: usize,
    /// Nothing until there is a server that answers.
    account: Option<Entity<SyncAccount>>,
    is_unclaimed: bool,
    /// Nothing until the server said it.
    vaults: Option<Vec<RemoteVault>>,
    /// The folders of this computer that belong to a vault.
    here: LinkedFolders,
    /// What other people invite the account to.
    invites: Vec<VaultInvite>,
    /// The email of the account while it is not confirmed. The server keeps invitations back then.
    unconfirmed: Option<String>,
    has_asked_to_confirm: bool,
    /// The link that opened the app, before the person says that its server may be asked.
    opened_invite: Option<Invite>,
    /// The invitation that the person goes after.
    invited: Option<Invited>,
    /// What waits for the keys of the account, which only private vaults need.
    after_keys: Option<AfterKeys>,
    /// Whether the person knows that someone signed this computer out.
    knows_removal: bool,
    invite_link: Entity<TextField>,
    address: Entity<TextField>,
    code: Entity<TextField>,
    password: Entity<PasswordField>,
    problem: Option<SharedString>,
    is_busy: bool,
    task: Task<()>,
    choosing: Task<()>,
    _account_changes: Option<Subscription>,
    _submits: Vec<Subscription>,
}

enum Stage {
    /// The address of a server of one's own.
    Server {
        /// Whether the server was asked in vain.
        has_failed: bool,
    },
    /// The link of an invitation.
    Invitation,
    /// The question whether to join.
    Invited,
    Refused(Refusal),
    /// Someone ended the access of this computer to the account with this email.
    SignedOut(String),
    /// The account with this email was deleted.
    AccountDeleted(String),
    /// The person lost the vault with this name.
    NotMember(SharedString),
    /// The keychain or the server is asked.
    Connecting,
    Browser {
        wait: BrowserWait,
        shows_code: bool,
        /// The person is in, and the account is on its way.
        is_over: bool,
    },
    /// The password, which opens the keys of the account.
    Unlock,
    NewKey {
        is_saved: bool,
    },
    Vaults,
    /// The person is in, and the server did not say yet how the vault opens.
    Joined(RemoteVault),
    /// Another member has to give the key of the vault.
    Waiting(RemoteVault),
    Download {
        vault: RemoteVault,
        folder: PathBuf,
    },
    Arriving(Box<Arrival>),
    /// The question who can read the vault that a folder becomes.
    Protection(NewVault),
    /// A folder of this computer becomes a vault of the account.
    Adding(NewVault),
    /// The same folder, which the server refused.
    Plan(NewVault),
}

fn why_signed_out(client: &Client) -> sync_client::Result<Option<Stage>> {
    if let Some(deleted) = client.deleted_account()? {
        return Ok(Some(Stage::AccountDeleted(deleted.email)));
    }
    Ok(client.removed_from()?.map(Stage::SignedOut))
}

#[derive(Clone)]
struct NewVault {
    folder: PathBuf,
    mode: EncryptionMode,
}

enum AfterKeys {
    Open(RemoteVault),
    Accept,
    Add(NewVault),
}

/// How a vault of the list opens.
#[derive(Clone, Copy)]
pub(crate) enum Way {
    Download,
    Wait,
    /// No member can open what is in it.
    Lost,
}

/// Nothing when only the server can tell.
pub(crate) fn way_into(vault: &RemoteVault) -> Option<Way> {
    if vault.has_key {
        return Some(Way::Download);
    }
    let summary = vault.summary.as_ref()?;
    if summary.has_member_keys || vault.role != Role::Owner {
        return Some(Way::Wait);
    }
    let has_content = vault.storage_used_bytes.is_some_and(|bytes| bytes > 0);
    has_content.then_some(Way::Lost)
}

fn way_with(key: &VaultKeyAccess) -> Way {
    match key {
        VaultKeyAccess::Open(_) | VaultKeyAccess::Unset => Way::Download,
        VaultKeyAccess::Waiting => Way::Wait,
        VaultKeyAccess::Lost => Way::Lost,
    }
}

/// What a person reads when an address is not that of a server they can use.
pub(crate) fn server_problem(server: &ServerUrl, error: &Error) -> SharedString {
    match error {
        Error::Offline(TransportError::Untrusted(reason)) => tr!(
            "{server} has a certificate that this computer does not trust. Check the address, \
             the certificate, and the date of this computer. Reason: {reason}."
        )
        .into(),
        Error::Offline(TransportError::Failed(_)) => {
            tr!("{server} did not answer. Check the address, and whether the server is running.")
                .into()
        }
        Error::Unexpected(WireError::OtherServer)
        | Error::NotFound
        | Error::NotFromServer { .. } => {
            tr!("Something answered at this address, but it is not a Pitaya server.").into()
        }
        Error::ServerTooOld => tr!(
            "This server is too old for this version of the app. Ask whoever runs it for an \
             update."
        )
        .into(),
        error => sentence(error),
    }
}

impl AccountStart {
    fn new(door: Door, start: Start, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| {
            TextField::new(tr!("Address"), window, cx).placeholder("https://sync.example.com")
        });
        let code = cx.new(|cx| TextField::new(tr!("Code from the Page"), window, cx));
        let password = cx.new(|cx| PasswordField::new(KEY_FIELD, window, cx));
        let invite_link = cx.new(|cx| {
            TextField::new(tr!("Invitation Link"), window, cx)
                .placeholder("https://sync.example.com/invite/…")
        });
        let submits = [
            cx.subscribe_in(&invite_link, window, |this, _, event, window, cx| {
                let is_here = matches!(this.stage, Stage::Invitation);
                this.follow(event, is_here, Self::look_at_invite, window, cx);
            }),
            cx.subscribe_in(&address, window, |this, _, event, window, cx| {
                let is_here = matches!(this.stage, Stage::Server { .. });
                this.follow(event, is_here, Self::use_address, window, cx);
            }),
            cx.subscribe_in(&code, window, |this, _, event, window, cx| {
                let is_here = matches!(this.stage, Stage::Browser { .. });
                this.follow(event, is_here, Self::use_code, window, cx);
            }),
            cx.subscribe_in(&password, window, |this, _, event, window, cx| {
                let is_here = matches!(this.stage, Stage::Unlock);
                this.follow(event, is_here, Self::unlock, window, cx);
            }),
        ];
        let mut this = Self {
            start,
            stage: Stage::Connecting,
            step: Step::default(),
            is_from_browser: false,
            refusals: 0,
            account: None,
            is_unclaimed: false,
            vaults: None,
            here: LinkedFolders::default(),
            invites: Vec::new(),
            unconfirmed: None,
            has_asked_to_confirm: false,
            opened_invite: None,
            invited: None,
            after_keys: None,
            knows_removal: false,
            invite_link,
            address,
            code,
            password,
            problem: None,
            is_busy: false,
            task: Task::ready(()),
            choosing: Task::ready(()),
            _account_changes: None,
            _submits: submits.into(),
        };
        if door == Door::Invitation {
            this.opened_invite = WaitingInvite::get(cx);
            WaitingInvite::set(None, cx);
            this.show(Stage::Invitation, window, cx);
            return this;
        }
        let official = cx.global::<SyncServices>().official.clone();
        match official.filter(|_| door == Door::Account) {
            Some(server) => this.use_account(SyncAccount::any_on(&server, cx), window, cx),
            None => this.show(Stage::Server { has_failed: false }, window, cx),
        }
        this
    }

    fn follow(
        &mut self,
        event: &TextFieldEvent,
        is_here: bool,
        submit: fn(&mut Self, &mut Window, &mut Context<Self>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A field also changes when another screen takes what was in it.
        if !is_here {
            return;
        }
        match event {
            TextFieldEvent::Submitted if !self.is_busy => submit(self, window, cx),
            TextFieldEvent::Changed => {
                self.problem = None;
                cx.notify();
            }
            TextFieldEvent::Submitted | TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
        }
    }

    /// What was going on belongs to the screen before, so it ends.
    fn show(&mut self, stage: Stage, window: &mut Window, cx: &mut Context<Self>) {
        self.task = Task::ready(());
        self.choosing = Task::ready(());
        self.problem = None;
        self.is_busy = false;
        self.password.update(cx, PasswordField::clear);
        let field = match &stage {
            Stage::Invitation => Some(self.invite_link.focus_handle(cx)),
            Stage::Server { .. } => Some(self.address.focus_handle(cx)),
            Stage::Unlock => Some(self.password.focus_handle(cx)),
            _ => None,
        };
        if let Some(field) = field {
            window.focus(&field, cx);
        }
        self.is_from_browser = matches!(self.stage, Stage::Browser { is_over: true, .. });
        self.refusals = 0;
        self.stage = stage;
        self.step.go_on();
        cx.notify();
    }

    /// Does something away from the window. Another screen ends it.
    fn work<R: Send + 'static>(
        &mut self,
        work: impl FnOnce() -> R + Send + 'static,
        done: impl FnOnce(&mut Self, R, &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let work = cx.background_spawn(async move { work() });
        self.wait_for(work, done, window, cx);
    }

    fn wait_for<R: 'static>(
        &mut self,
        work: Task<R>,
        done: impl FnOnce(&mut Self, R, &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.is_busy = true;
        self.problem = None;
        self.task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                done(this, result, window, cx);
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn use_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let written = self.address.read(cx).text(cx);
        let written = written.trim();
        let address = match written.contains("://") {
            true => written.to_owned(),
            false => format!("https://{written}"),
        };
        let server: ServerUrl = match address.parse() {
            Ok(server) => server,
            Err(error) => {
                self.stage = Stage::Server { has_failed: false };
                self.problem = Some(sentence(&error));
                return cx.notify();
            }
        };
        let account = SyncAccount::any_on(&server, cx);
        let checked = account.read(cx).check_server(cx);
        let done = move |this: &mut Self, checked, window: &mut Window, cx: &mut Context<Self>| {
            match checked {
                Ok(()) => this.use_account(account, window, cx),
                Err(error) => {
                    this.stage = Stage::Server { has_failed: true };
                    this.problem = Some(server_problem(&server, &error));
                }
            }
        };
        self.wait_for(checked, done, window, cx);
    }

    fn use_account(
        &mut self,
        account: Entity<SyncAccount>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show(Stage::Connecting, window, cx);
        let changes = cx.observe_in(&account, window, |this, _, window, cx| {
            this.follow_account(window, cx);
        });
        self._account_changes = Some(changes);
        self.account = Some(account.clone());
        account.update(cx, SyncAccount::load);
        self.follow_account(window, cx);
    }

    /// Whether the person is still on the way into the account.
    fn is_signing_in(&self) -> bool {
        matches!(
            self.stage,
            Stage::Connecting | Stage::Browser { .. } | Stage::Unlock | Stage::NewKey { .. }
        )
    }

    fn follow_account(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let Some(account) = self.account.as_ref().map(|account| account.read(cx)) else {
            return;
        };
        if account.is_busy() {
            return;
        }
        let has_new_key = account.new_recovery_key().is_some();
        match account.state().clone() {
            AccountState::Unknown => {}
            AccountState::Failed(problem) => {
                self.show(Stage::Connecting, window, cx);
                self.problem = Some(problem);
            }
            AccountState::SignedOut => {
                let waits = matches!(
                    self.stage,
                    Stage::Browser { .. }
                        | Stage::SignedOut(_)
                        | Stage::AccountDeleted(_)
                        | Stage::Invitation
                        | Stage::Refused(_)
                ) || matches!(self.stage, Stage::Connecting) && self.is_busy;
                // A vault that is on its way needs nobody to be signed in to open.
                if !waits && !matches!(self.stage, Stage::Arriving(_)) {
                    self.ask_server(window, cx);
                }
            }
            AccountState::SignedIn(_) if has_new_key => {
                if !matches!(self.stage, Stage::NewKey { .. }) {
                    self.show(Stage::NewKey { is_saved: false }, window, cx);
                }
            }
            AccountState::SignedIn(account) if self.after_keys.is_some() && !account.has_keys() => {
                if !matches!(self.stage, Stage::Unlock) {
                    self.show(Stage::Unlock, window, cx);
                }
            }
            AccountState::SignedIn(_) if !self.is_signing_in() => {}
            AccountState::SignedIn(_) if self.after_keys.is_some() => {
                self.go_on_with_keys(window, cx)
            }
            AccountState::SignedIn(_) if self.invited.is_some() => {
                self.show(Stage::Invited, window, cx);
            }
            AccountState::SignedIn(_) => self.show_vaults(window, cx),
        }
    }

    /// Finds out how people sign in to the server.
    fn ask_server(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        self.show(Stage::Connecting, window, cx);
        let client = account.read(cx).client().clone();
        let looks_for_removal = !self.knows_removal && self.invited.is_none();
        let work = move || {
            let ended = match looks_for_removal {
                true => why_signed_out(&client).unwrap_or_else(|error| {
                    log::warn!("cannot tell why this computer is signed out: {error}");
                    None
                }),
                false => None,
            };
            match ended {
                Some(stage) => Err(Box::new(stage)),
                None => Ok(client.capabilities()),
            }
        };
        let done = |this: &mut Self,
                    answer: Result<_, Box<Stage>>,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let answer = match answer {
                Ok(answer) => answer,
                Err(stage) => return this.show(*stage, window, cx),
            };
            match answer {
                Ok(Capabilities {
                    browser_sign_in: true,
                    is_unclaimed,
                    ..
                }) => {
                    this.is_unclaimed = is_unclaimed;
                    this.open_browser(window, cx);
                }
                Ok(_) => this.problem = Some(sentence(&Error::ServerTooOld)),
                Err(error) => this.problem = Some(sentence(&error)),
            }
        };
        self.work(work, done, window, cx);
    }

    fn try_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        match account.read(cx).state() {
            AccountState::Failed(_) => account.update(cx, SyncAccount::reload),
            _ => self.ask_server(window, cx),
        }
    }

    fn open_browser(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        let page = match self.is_unclaimed {
            true => BrowserPage::Register,
            false => BrowserPage::SignIn,
        };
        let sign_in = account.read(cx).client().sign_in_with_browser(page);
        let started = sign_in.and_then(|sign_in| BrowserWait::start(sign_in, cx));
        let (wait, answer) = match started {
            Ok(started) => started,
            Err(error) => {
                self.show(Stage::Connecting, window, cx);
                self.problem = Some(sentence(&error));
                return;
            }
        };
        cx.open_url(wait.page());
        self.code.update(cx, |code, cx| code.set_text("", cx));
        self.show(
            Stage::Browser {
                wait,
                shows_code: false,
                is_over: false,
            },
            window,
            cx,
        );
        self.choosing = cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            this.update_in(cx, |this, window, cx| match answer {
                Some(Ok(_)) => {
                    window.activate_window();
                    this.end_browser(cx);
                    account.update(cx, SyncAccount::reload);
                }
                Some(Err(error)) => {
                    this.problem = Some(sentence(&error));
                    cx.notify();
                }
                None => {}
            })
            .ok();
        });
    }

    fn end_browser(&mut self, cx: &mut Context<Self>) {
        if let Stage::Browser { is_over, .. } = &mut self.stage {
            *is_over = true;
            cx.notify();
        }
    }

    fn show_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Stage::Browser { shows_code, .. } = &mut self.stage {
            *shows_code = true;
            window.focus(&self.code.focus_handle(cx), cx);
            cx.notify();
        }
    }

    fn use_code(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Stage::Browser { wait, .. }, Some(account)) = (&self.stage, self.account.clone())
        else {
            return;
        };
        let sign_in = wait.sign_in();
        let code = self.code.read(cx).text(cx);
        let done =
            move |this: &mut Self, answer, _: &mut Window, cx: &mut Context<Self>| match answer {
                Ok(_) => {
                    this.end_browser(cx);
                    account.update(cx, SyncAccount::reload);
                }
                Err(error) => this.problem = Some(code_problem(&error)),
            };
        self.work(move || sign_in.finish_with(&code), done, window, cx);
    }

    fn has_keys(&self, cx: &App) -> bool {
        let account = self.account.as_ref().map(|account| account.read(cx));
        account
            .and_then(SyncAccount::signed_in)
            .is_some_and(Account::has_keys)
    }

    /// Asks for the password first when the keys are closed.
    fn with_keys(&mut self, after: AfterKeys, window: &mut Window, cx: &mut Context<Self>) {
        self.after_keys = Some(after);
        match self.has_keys(cx) {
            true => self.go_on_with_keys(window, cx),
            false => self.show(Stage::Unlock, window, cx),
        }
    }

    fn go_on_with_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.after_keys.take() {
            Some(AfterKeys::Open(vault)) => {
                let mut listed = self.vaults.iter().flatten();
                let stage = match listed.any(|known| known.id == vault.id) {
                    true => Stage::Vaults,
                    false => Stage::Joined(vault.clone()),
                };
                self.show(stage, window, cx);
                self.ask_way(vault, window, cx);
            }
            Some(AfterKeys::Accept) => {
                self.show(Stage::Invited, window, cx);
                self.accept(window, cx);
            }
            Some(AfterKeys::Add(new)) => self.add(new, window, cx),
            None => {}
        }
    }

    /// Goes back from the question for the password.
    fn go_on_without_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.after_keys.take() {
            Some(AfterKeys::Accept) => self.show(Stage::Invited, window, cx),
            Some(AfterKeys::Add(new)) => self.show(Stage::Protection(new), window, cx),
            Some(AfterKeys::Open(_)) | None => self.show_vaults(window, cx),
        }
    }

    fn unlock(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        let password = self.password.read(cx);
        if password.is_empty() {
            return;
        }
        let password = Secret::new(password.text());
        let opened = account.update(cx, |account, cx| account.unlock(password, cx));
        let done = |this: &mut Self, opened, _: &mut Window, _: &mut Context<Self>| match opened {
            Ok(()) => {}
            Err(Error::WrongPassword) => {
                this.refusals += 1;
                this.problem = Some(WRONG_KEY.into());
            }
            Err(error) => this.problem = Some(sentence(&error)),
        };
        self.wait_for(opened, done, window, cx);
    }

    fn forgot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.clone() else {
            return;
        };
        let opened = account.update(cx, |account, cx| {
            account.open_page(Client::forgotten_password_page, cx)
        });
        let done = |this: &mut Self, opened, _: &mut Window, cx: &mut Context<Self>| match opened {
            Ok(()) => {}
            Err(error) => this.fail(&error, cx),
        };
        self.wait_for(opened, done, window, cx);
    }

    /// Says what went wrong with the account, and lets the person sign in again when that helps.
    fn fail(&mut self, error: &Error, cx: &mut Context<Self>) {
        self.problem = Some(sentence(error));
        if let (Error::SignedOut, Some(account)) = (error, &self.account) {
            account.update(cx, SyncAccount::reload);
        }
    }

    fn sign_in_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.knows_removal = true;
        self.ask_server(window, cx);
    }

    fn leave(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.start.clone();
        cx.defer(move |cx| start.leave(cx));
    }

    fn sign_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self._account_changes = None;
        if let Some(account) = self.account.take() {
            account.update(cx, |account, cx| account.sign_out(cx).detach());
        }
        self.leave(window, cx);
    }

    fn show_vaults(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.as_ref() else {
            return;
        };
        let client = account.read(cx).client().clone();
        self.show(Stage::Vaults, window, cx);
        let here = folders_here(cx);
        // The vaults open without these two, so nobody has to hear when they do not come.
        let asked = client.clone();
        let invites = cx.background_spawn(async move {
            let invites = asked.invites().unwrap_or_else(|error| {
                log::warn!("the invitations did not load: {error}");
                Vec::new()
            });
            let waiting = invites.into_iter().filter(|invite| !invite.accepted);
            waiting.collect::<Vec<_>>()
        });
        let asked = client.clone();
        let unconfirmed = cx.background_spawn(async move {
            unconfirmed_email(&asked).unwrap_or_else(|error| {
                log::warn!("cannot tell if the email is confirmed: {error}");
                None
            })
        });
        let answer = cx.background_spawn(async move {
            let vaults = client.vaults_with_summary();
            (vaults, here.await, invites.await, unconfirmed.await)
        });
        let done = |this: &mut Self,
                    (vaults, here, invites, unconfirmed),
                    _: &mut Window,
                    cx: &mut Context<Self>| {
            this.here = here;
            this.invites = invites;
            this.unconfirmed = unconfirmed;
            match vaults {
                Ok(vaults) => this.vaults = Some(vaults),
                Err(error) => this.fail(&error, cx),
            }
        };
        self.wait_for(answer, done, window, cx);
    }

    fn folder_of(&self, vault: &RemoteVault, cx: &App) -> Option<&PathBuf> {
        let server = self.account.as_ref()?.read(cx).server().clone();
        let folder = self.here.get(&(server, vault.id.clone()));
        folder.map(|folder| &folder.path)
    }

    fn has_vaults_here(&self, cx: &App) -> bool {
        let vaults = self.vaults.iter().flatten();
        vaults
            .into_iter()
            .any(|vault| self.folder_of(vault, cx).is_some())
    }

    fn choose(&mut self, vault: RemoteVault, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(folder) = self.folder_of(&vault, cx).cloned() {
            return self.open(folder, window, cx);
        }
        let is_private = vault.encryption_mode == EncryptionMode::EndToEnd;
        match way_into(&vault) {
            Some(Way::Lost) => self.go(Way::Lost, vault, window, cx),
            _ if is_private && !self.has_keys(cx) => {
                self.with_keys(AfterKeys::Open(vault), window, cx);
            }
            Some(way) => self.go(way, vault, window, cx),
            None => self.ask_way(vault, window, cx),
        }
    }

    /// Asks the server whether and how a vault opens now.
    fn ask_way(&mut self, vault: RemoteVault, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.as_ref() else {
            return;
        };
        let (client, id) = (account.read(cx).client().clone(), vault.id.clone());
        let done = |this: &mut Self, access, window: &mut Window, cx: &mut Context<Self>| {
            let way = match access {
                Ok(key) => way_with(&key),
                Err(Error::NoAccess(_) | Error::NotFound) => {
                    return this.show(Stage::NotMember(name_of(&vault)), window, cx);
                }
                Err(error) => return this.fail(&error, cx),
            };
            this.go(way, vault, window, cx);
        };
        self.work(move || client.vault_key(&id), done, window, cx);
    }

    fn go(&mut self, way: Way, vault: RemoteVault, window: &mut Window, cx: &mut Context<Self>) {
        match way {
            Way::Lost => {
                self.show_vaults(window, cx);
                self.problem = Some(sentence(&DownloadError::KeyLost));
            }
            Way::Wait => {
                self.show(Stage::Waiting(vault.clone()), window, cx);
                self.watch(vault, window, cx);
            }
            Way::Download => {
                let folder = free_folder(&usual_place(cx), &vault);
                self.show(Stage::Download { vault, folder }, window, cx);
            }
        }
    }

    /// Goes on by itself once someone gave the key.
    fn watch(&mut self, vault: RemoteVault, window: &Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.as_ref() else {
            return;
        };
        let client = account.read(cx).client().clone();
        self.task = cx.spawn_in(window, async move |this, cx| {
            let is_member = loop {
                cx.background_executor().timer(LOOK_AGAIN).await;
                let (client, id) = (client.clone(), vault.id.clone());
                let access = cx.background_spawn(async move { client.vault_key(&id) });
                match access.await {
                    Ok(VaultKeyAccess::Open(_)) => break true,
                    Ok(_) => {}
                    Err(error @ (Error::SignedOut | Error::KeysLocked)) => {
                        this.update(cx, |this, cx| this.fail(&error, cx)).ok();
                        return;
                    }
                    Err(Error::NoAccess(_) | Error::NotFound) => break false,
                    Err(error) => log::info!("cannot tell whether a vault opens: {error}"),
                }
            };
            this.update_in(cx, |this, window, cx| {
                if is_member {
                    return this.go(Way::Download, vault, window, cx);
                }
                this.show(Stage::NotMember(name_of(&vault)), window, cx);
            })
            .ok();
        });
    }

    fn confirm_email(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.as_ref() else {
            return;
        };
        let client = account.read(cx).client().clone();
        let done = |this: &mut Self, sent, _: &mut Window, _: &mut Context<Self>| match sent {
            Ok(()) => this.has_asked_to_confirm = true,
            Err(error) => this.problem = Some(sentence(&error)),
        };
        self.work(move || client.confirm_email_again(), done, window, cx);
    }

    fn choose_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(tr!("Choose").into()),
        });
        self.choosing = cx.spawn_in(window, async move |this, cx| {
            let chosen = chosen.await;
            this.update(cx, |this, cx| {
                match (chosen, &mut this.stage) {
                    (Ok(Ok(Some(paths))), Stage::Download { vault, folder }) => {
                        if let Some(path) = paths.into_iter().next() {
                            *folder = free_folder(&path, vault);
                            this.problem = None;
                        }
                    }
                    (Ok(Err(error)), _) => this.problem = Some(error.to_string().into()),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        });
    }

    fn download(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Stage::Download { vault, folder }, Some(account)) =
            (&self.stage, self.account.as_ref())
        else {
            return;
        };
        let client = account.read(cx).client().clone();
        let server = server_at(client.server(), cx);
        let (name, remote) = (name_of(vault), vault.clone());
        let folder = folder.clone();
        let made = arrival::make_folder(client.clone(), server, remote, folder.clone(), cx);
        let done = |this: &mut Self, made, window: &mut Window, cx: &mut Context<Self>| match made {
            Ok(()) => this.fill(name, folder, client, window, cx),
            Err(error) => {
                log::error!("could not download a vault: {error}");
                match error {
                    DownloadError::Link(LinkError::Server(error)) => this.fail(&error, cx),
                    error => this.problem = Some(sentence(&error)),
                }
            }
        };
        self.wait_for(made, done, window, cx);
    }

    fn fill(
        &mut self,
        name: SharedString,
        folder: PathBuf,
        client: Client,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let place = folder.clone();
        let done = |this: &mut Self, sync, window: &mut Window, cx: &mut Context<Self>| match sync {
            Ok(sync) => {
                let arrival = Arrival::new(name, folder, sync, window, cx);
                this.show(Stage::Arriving(Box::new(arrival)), window, cx);
            }
            Err(error) => {
                // An open vault shows what keeps its notes away, and tries again.
                log::warn!("a vault opens before its notes: {error}");
                this.open(folder, window, cx);
            }
        };
        self.work(move || arrival::fill(&client, &place), done, window, cx);
    }

    /// Opens the vault, also before all of its notes are here. The rest comes while it is open.
    fn open_arrived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Arriving(arrival) = &mut self.stage else {
            return;
        };
        let (folder, ended) = (arrival.folder().to_owned(), arrival.end());
        let done = |this: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            this.open(folder, window, cx);
        };
        let ended = cx.background_spawn(ended);
        self.wait_for(ended, done, window, cx);
    }

    fn open(&self, folder: PathBuf, window: &Window, cx: &mut Context<Self>) {
        let start = self.start.clone();
        cx.defer_in(window, move |_, window, cx| start.open(folder, window, cx));
    }

    fn add(&mut self, new: NewVault, window: &mut Window, cx: &mut Context<Self>) {
        let Some(account) = self.account.as_ref() else {
            return;
        };
        if new.mode == EncryptionMode::EndToEnd && !self.has_keys(cx) {
            return self.with_keys(AfterKeys::Add(new), window, cx);
        }
        let client = account.read(cx).client().clone();
        let server = server_at(client.server(), cx);
        self.show(Stage::Adding(new.clone()), window, cx);
        AppStore::remember_vault(&new.folder, None, &new.folder, cx);
        let NewVault { folder, mode } = new.clone();
        let work = move || put_in_account(&folder, &client, &server, mode, None);
        let done = |this: &mut Self, added, window: &mut Window, cx: &mut Context<Self>| match added
        {
            Ok(()) => this.open(new.folder, window, cx),
            Err(LinkError::Server(Error::PlanLimit(_))) => {
                this.show(Stage::Plan(new), window, cx);
            }
            Err(error) => this.problem = Some(sentence(&error)),
        };
        self.work(work, done, window, cx);
    }

    fn new_vault(&self) -> Option<&NewVault> {
        match &self.stage {
            Stage::Protection(new) | Stage::Adding(new) | Stage::Plan(new) => Some(new),
            _ => None,
        }
    }

    fn add_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(new) = self.new_vault().cloned() {
            self.add(new, window, cx);
        }
    }

    fn choose_mode(&mut self, mode: EncryptionMode, cx: &mut Context<Self>) {
        if let Stage::Protection(new) = &mut self.stage {
            new.mode = mode;
            cx.notify();
        }
    }

    /// Opens the folder that the account did not get, as a vault of this computer alone.
    fn open_without_sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.new_vault().map(|new| new.folder.clone()) else {
            return;
        };
        let place = folder.clone();
        let work = move || keep_out_of_account(&place);
        let done = |this: &mut Self, ended, window: &mut Window, cx: &mut Context<Self>| match ended
        {
            Ok(()) => this.open(folder, window, cx),
            Err(error) => this.problem = Some(sentence(&error)),
        };
        self.work(work, done, window, cx);
    }
}

impl AccountScreens for AccountStart {
    fn can_go_back(&self) -> bool {
        // A key that shows once and a vault on its way are not left by accident.
        match self.stage {
            Stage::NewKey { .. } | Stage::Arriving(_) | Stage::Adding(_) | Stage::Plan(_) => false,
            Stage::Download { .. } | Stage::Invited => !self.is_busy,
            _ => true,
        }
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let went_back = self.leave_screen(window, cx);
        self.step.turn_back();
        went_back
    }

    fn come_back(&mut self, _: &mut Context<Self>) {
        self.step.turn_back();
    }

    fn connect(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let mode = EncryptionMode::Managed;
        self.show(Stage::Protection(NewVault { folder, mode }), window, cx);
    }
}

impl AccountStart {
    /// Returns false when the screen before this one belongs to the page.
    fn leave_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.stage {
            Stage::Waiting(_)
            | Stage::Joined(_)
            | Stage::Download { .. }
            | Stage::NotMember(_)
            | Stage::Protection(_) => self.show_vaults(window, cx),
            Stage::Invited => self.not_now(window, cx),
            Stage::Unlock => self.go_on_without_keys(window, cx),
            Stage::Connecting | Stage::Browser { .. } if self.invited.is_some() => {
                self.invited = None;
                self._account_changes = None;
                self.account = None;
                self.show(Stage::Invitation, window, cx);
            }
            Stage::Connecting | Stage::Browser { .. }
                if !self.address.read(cx).text(cx).is_empty() =>
            {
                self._account_changes = None;
                self.account = None;
                self.show(Stage::Server { has_failed: false }, window, cx);
            }
            _ => return false,
        }
        true
    }
}
