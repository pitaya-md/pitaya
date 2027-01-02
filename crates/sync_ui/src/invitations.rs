use gpui::{
    App, AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window, div,
};
use language::{Text, tr};
use rustc_hash::FxHashSet;
use settings_ui::{SettingsRow, SettingsSection};
use sync::{
    Role, VaultId,
    wire::{InvitePreview, RemoteVault, VaultInvite},
};
use sync_client::{Client, Error, InviteSecrets, Joined, Result, ServerUrl, VaultKeyAccess};
use ui::{Spinner, TextField, TextFieldEvent, rems_from_px};

use crate::{
    BrowserSignInView, SyncAccount, SyncServices, VaultSync,
    account_choice::{account_choice, signed_in_beside},
    form::{button, buttons, confirm, field, role_name, time},
    links::{Invite, WaitingInvite},
    sentence, sharing_problem,
    unlock::open_keys,
};

/// Someone accepted an invitation here.
pub(crate) struct JoinedVault {
    pub account: Entity<SyncAccount>,
    pub vault: RemoteVault,
    /// Whether the account has the key already, so that the notes can come.
    pub can_open: bool,
    /// Whether a folder of this computer belongs to the vault.
    pub is_here: bool,
}

impl EventEmitter<JoinedVault> for Invitations {}

/// The invitations of the accounts, and the one of a link. Only the person accepts one, and a server
/// that no account here uses is asked about a link only when the person agrees.
pub(crate) struct Invitations {
    received: Vec<Received>,
    typed: Entity<TextField>,
    typed_problem: Option<SharedString>,
    link: Option<Opened>,
    /// What went wrong with an invitation, by its id. The one of the link has none.
    problem: Option<(Option<String>, SharedString)>,
    /// What to know about a vault that was joined and cannot be opened yet.
    waits_for_key: Option<(SharedString, SharedString)>,
    /// The vaults that a folder of this computer belongs to.
    pub here: FxHashSet<(ServerUrl, VaultId)>,
    is_busy: bool,
    task: Task<()>,
    _resumed: Vec<Subscription>,
    _subscriptions: [Subscription; 3],
}

struct Received {
    account: Entity<SyncAccount>,
    invites: Vec<VaultInvite>,
    /// The email of the account while it is not confirmed. The server keeps invitations back then.
    unconfirmed: Option<String>,
    confirmation: Confirmation,
    is_asked: bool,
    problem: Option<SharedString>,
    asking: Task<()>,
    _changes: Subscription,
}

/// What became of the request for another email with the link that confirms the address.
#[derive(Default)]
enum Confirmation {
    #[default]
    NotAsked,
    Asking {
        _task: Task<()>,
    },
    Sent,
    Failed(SharedString),
}

pub(crate) fn unconfirmed_email(client: &Client) -> Result<Option<String>> {
    if !client.capabilities()?.confirms_email {
        return Ok(None);
    }
    let profile = client.profile()?;
    Ok((!profile.is_email_confirmed).then_some(profile.email))
}

/// The link that the person looks at.
struct Opened {
    invite: Invite,
    /// Nothing until the server may be asked.
    account: Option<Entity<SyncAccount>>,
    /// Nothing while the server is asked.
    preview: Option<Result<InvitePreview, SharedString>>,
    sign_in: Option<Entity<BrowserSignInView>>,
    asking: Task<()>,
}

impl Opened {
    /// Whether an invitation of the list is the one of the link. Only the link has the key, so it
    /// takes the place of the other.
    fn shows(&self, account: &Entity<SyncAccount>, invite: &VaultInvite) -> bool {
        let Some(Ok(preview)) = &self.preview else {
            return false;
        };
        self.account.as_ref() == Some(account)
            && preview.vault_name == invite.vault_name
            && preview.expires_at == invite.expires_at
    }
}

/// What a person reads when an invitation cannot be used.
pub(crate) fn invite_problem(error: &Error) -> SharedString {
    let code = match error {
        Error::NotFound => return tr!("This invitation does not exist any more").into(),
        Error::NoAccess(refused) | Error::Rejected(refused) => refused.code.as_deref(),
        _ => None,
    };
    match code {
        Some("already_exists") => tr!("This invitation was used already").into(),
        Some("invite_expired") => tr!("This invitation has expired. Ask for another one").into(),
        Some("vault_access_denied") => tr!("This invitation is for another account").into(),
        Some("email_not_verified") => tr!(
            "Confirm your email address on this server first, or use the link of the invitation"
        )
        .into(),
        _ => sharing_problem(error),
    }
}

/// Why an invitation was not accepted. The server refuses a used one like a member who accepts one.
fn refusal(error: &Error, is_still_open: impl FnOnce() -> bool) -> SharedString {
    let is_taken = matches!(error, Error::Rejected(refused)
        if refused.code.as_deref() == Some("already_exists"));
    if is_taken && is_still_open() {
        return tr!("You are in this vault already. The invitation was not used").into();
    }
    invite_problem(error)
}

pub(crate) fn vault_name(name: &str) -> SharedString {
    match name.trim() {
        "" => tr!("Untitled Vault").into(),
        name => name.to_owned().into(),
    }
}

fn about(
    inviter: Option<&str>,
    role: Role,
    expires_at: Option<&str>,
    server: &ServerUrl,
    cx: &App,
) -> String {
    let inviter = inviter.map(str::trim).filter(|name| !name.is_empty());
    let expires = expires_at.and_then(|at| at.parse().ok());
    let is_official = cx.global::<SyncServices>().official.as_ref() == Some(server);
    let facts = [
        Some(match inviter {
            Some(name) => tr!("{name} invites you as {role}", role = role_name(role)),
            None => tr!("Invites you as {role}", role = role_name(role)),
        }),
        expires.map(|at| tr!("until {date}", date = time(at))),
        (!is_official).then(|| server.to_string()),
    ];
    let facts: Vec<_> = facts.into_iter().flatten().collect();
    facts.join(" · ")
}

/// Whether an email has the first letter and the domain of the address that was invited.
fn fits_hint(email: &str, hint: &str) -> bool {
    let parts = |email: &str| {
        let (name, domain) = email.trim().rsplit_once('@')?;
        Some((name.to_lowercase().chars().next()?, domain.to_lowercase()))
    };
    parts(email).is_some_and(|email| Some(email) == parts(hint))
}

/// Joins a vault and finds out whether it opens. The invitation is used up when this succeeds.
fn join(
    client: &Client,
    accept: impl FnOnce(&Client) -> Result<Joined>,
) -> Result<(RemoteVault, Result<bool>)> {
    let Joined { vault, key } = accept(client)?;
    let can_open = match key {
        Some(Err(error)) => Err(error),
        _ => client
            .vault_key(&vault.id)
            .map(|key| matches!(key, VaultKeyAccess::Open(_))),
    };
    Ok((vault, can_open))
}

impl Invitations {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let typed = cx.new(|cx| {
            TextField::new(tr!("Invitation Link"), window, cx)
                .placeholder("https://sync.example.com/invite/…")
        });
        let subscriptions = [
            cx.subscribe(&typed, |this, _, event, cx| match event {
                TextFieldEvent::Submitted => this.use_typed(cx),
                TextFieldEvent::Changed => cx.notify(),
                TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
            }),
            cx.observe_global::<WaitingInvite>(Self::follow_link),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.ask_the_unconfirmed(cx);
                }
            }),
        ];
        let mut this = Self {
            received: Vec::new(),
            typed,
            typed_problem: None,
            link: None,
            problem: None,
            waits_for_key: None,
            here: FxHashSet::default(),
            is_busy: false,
            task: Task::ready(()),
            _resumed: Vec::new(),
            _subscriptions: subscriptions,
        };
        this.follow_link(cx);
        this
    }

    /// Shows the invitations of an account, now and when someone signs in to it.
    pub fn follow(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        if self.received.iter().any(|known| known.account == *account) {
            return;
        }
        let changes = cx.observe(account, |this, account, cx| {
            this.ask(&account, false, cx);
            this.look_when_known(cx);
        });
        self.received.push(Received {
            account: account.clone(),
            invites: Vec::new(),
            unconfirmed: None,
            confirmation: Confirmation::default(),
            is_asked: false,
            problem: None,
            asking: Task::ready(()),
            _changes: changes,
        });
        account.update(cx, SyncAccount::load);
        self.ask(account, false, cx);
        self.look_when_known(cx);
    }

    /// Asks the server for the invitations, once or again.
    pub fn ask(&mut self, account: &Entity<SyncAccount>, is_again: bool, cx: &mut Context<Self>) {
        cx.notify();
        let mut received = self.received.iter_mut();
        let Some(received) = received.find(|received| received.account == *account) else {
            return;
        };
        if account.read(cx).signed_in().is_none() {
            received.invites.clear();
            received.unconfirmed = None;
            received.confirmation = Confirmation::default();
            received.problem = None;
            received.is_asked = false;
            received.asking = Task::ready(());
            return;
        }
        if received.is_asked && !is_again {
            return;
        }
        received.is_asked = true;
        let client = account.read(cx).client().clone();
        let answer = cx.background_spawn(async move {
            let unconfirmed = unconfirmed_email(&client)
                .inspect_err(|error| log::warn!("cannot tell if the email is confirmed: {error}"));
            (client.invites(), unconfirmed.ok().flatten())
        });
        let account = account.clone();
        received.asking = cx.spawn(async move |this, cx| {
            let (invites, unconfirmed) = answer.await;
            this.update(cx, |this, cx| {
                let mut received = this.received.iter_mut();
                if let Some(received) = received.find(|received| received.account == account) {
                    received.unconfirmed = unconfirmed;
                    match invites {
                        Ok(invites) => {
                            let waiting = invites.into_iter().filter(|invite| !invite.accepted);
                            received.invites = waiting.collect();
                            received.problem = None;
                        }
                        Err(error) => received.problem = Some(sentence(&error)),
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// The person may come back from the browser, where they opened the link of the email.
    fn ask_the_unconfirmed(&mut self, cx: &mut Context<Self>) {
        let received = self.received.iter();
        let waiting = received.filter(|received| received.unconfirmed.is_some());
        let accounts: Vec<_> = waiting.map(|received| received.account.clone()).collect();
        for account in accounts {
            self.ask(&account, true, cx);
        }
    }

    fn confirm_again(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        let mut received = self.received.iter_mut();
        let Some(received) = received.find(|received| received.account == *account) else {
            return;
        };
        let client = account.read(cx).client().clone();
        let sent = cx.background_spawn(async move { client.confirm_email_again() });
        let account = account.clone();
        let task = cx.spawn(async move |this, cx| {
            let sent = sent.await;
            this.update(cx, |this, cx| {
                let mut received = this.received.iter_mut();
                if let Some(received) = received.find(|received| received.account == account) {
                    received.confirmation = match sent {
                        Ok(_) => Confirmation::Sent,
                        Err(error) => Confirmation::Failed(sentence(&error)),
                    };
                }
                cx.notify();
            })
            .ok();
        });
        received.confirmation = Confirmation::Asking { _task: task };
        cx.notify();
    }

    fn use_typed(&mut self, cx: &mut Context<Self>) {
        let text = self.typed.read(cx).text(cx);
        match text.parse::<Invite>() {
            Ok(invite) => {
                self.typed_problem = None;
                self.typed.update(cx, |typed, cx| typed.set_text("", cx));
                WaitingInvite::set(Some(invite), cx);
            }
            Err(error) => self.typed_problem = Some(sentence(&error)),
        }
        cx.notify();
    }

    fn follow_link(&mut self, cx: &mut Context<Self>) {
        let waiting = WaitingInvite::get(cx);
        if waiting.as_ref() == self.link.as_ref().map(|link| &link.invite) {
            return;
        }
        self.problem = None;
        self.link = waiting.map(|invite| Opened {
            invite,
            account: None,
            preview: None,
            sign_in: None,
            asking: Task::ready(()),
        });
        self.look_when_known(cx);
        cx.notify();
    }

    /// A server where someone is signed in on this computer may be asked right away.
    fn look_when_known(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.as_ref().filter(|link| link.account.is_none()) else {
            return;
        };
        let known = self.received.iter().map(|received| &received.account);
        let account = known.into_iter().find(|account| {
            let account = account.read(cx);
            account.signed_in().is_some() && Some(account.server()) == link.invite.server.as_ref()
        });
        if let Some(account) = account {
            self.look(&account.clone(), cx);
        }
    }

    /// Asks the server what the link invites to.
    fn look(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        let Some(link) = &mut self.link else {
            return;
        };
        let client = account.read(cx).client().clone();
        let token = link.invite.secrets.token.clone();
        let preview = cx.background_spawn(async move { client.preview_invite(&token) });
        link.account = Some(account.clone());
        link.preview = None;
        link.asking = cx.spawn(async move |this, cx| {
            let preview = preview.await;
            this.update(cx, |this, cx| {
                if let Ok(preview) = &preview
                    && let Some(invited) = this.invited_account(preview, cx)
                    && let Some(link) = &mut this.link
                {
                    link.account = Some(invited);
                }
                if let Some(link) = &mut this.link {
                    link.preview = Some(preview.map_err(|error| invite_problem(&error)));
                }
                cx.notify();
            })
            .ok();
        });
        self.follow(account, cx);
        cx.notify();
    }

    /// Another account that is signed in on the server, when the invitation is for its email and not
    /// for that of the account that asked.
    fn invited_account(&self, preview: &InvitePreview, cx: &App) -> Option<Entity<SyncAccount>> {
        let hint = preview.invitee_email_hint.as_deref()?;
        let asked = self.link.as_ref()?.account.as_ref()?;
        let fits = |account: &Entity<SyncAccount>| {
            let email = account.read(cx).email();
            email.is_some_and(|email| fits_hint(email, hint))
        };
        if fits(asked) {
            return None;
        }
        signed_in_beside(asked, cx).into_iter().find(fits)
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        let server = self.link.as_ref().and_then(|link| link.invite.asks(cx));
        if let Some(server) = server {
            let account = SyncAccount::any_on(&server, cx);
            self.look(&account, cx);
        }
    }

    /// Does something with one invitation. Nothing else starts meanwhile.
    fn work<R: Send + 'static>(
        &mut self,
        invite: Option<String>,
        work: Task<Result<R, SharedString>>,
        done: impl FnOnce(&mut Self, R, &mut Window, &mut Context<Self>) + 'static,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.is_busy = true;
        self.problem = None;
        self.waits_for_key = None;
        self.task = cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            this.update_in(cx, |this, window, cx| {
                this.is_busy = false;
                match result {
                    Ok(result) => done(this, result, window, cx),
                    Err(problem) => this.problem = Some((invite, problem)),
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn accept_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = self.link.as_ref().filter(|_| !self.is_busy) else {
            return;
        };
        let Some(account) = link.account.clone() else {
            return;
        };
        let invite = link.invite.clone();
        // Only a private vault has a key in its link.
        let keys = match invite.secrets.key {
            Some(_) => open_keys(&account, window, cx),
            None => Task::ready(true),
        };
        cx.spawn_in(window, async move |this, cx| {
            if keys.await {
                this.update_in(cx, |this, window, cx| {
                    let is_same = this.link.as_ref().is_some_and(|link| link.invite == invite);
                    if is_same && !this.is_busy {
                        this.join_by_link(account, invite.secrets, window, cx);
                    }
                })
                .ok();
            }
        })
        .detach();
    }

    fn join_by_link(
        &mut self,
        account: Entity<SyncAccount>,
        secrets: InviteSecrets,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let client = account.read(cx).client().clone();
        let joined = cx.background_spawn(async move {
            join(&client, |client| client.accept_invite_link(&secrets))
                .map_err(|error| refusal(&error, || client.preview_invite(&secrets.token).is_ok()))
        });
        let done = |this: &mut Self, joined, window: &mut Window, cx: &mut Context<Self>| {
            WaitingInvite::set(None, cx);
            this.open_joined(account, joined, window, cx);
        };
        self.work(None, joined, done, window, cx);
    }

    fn accept(
        &mut self,
        account: &Entity<SyncAccount>,
        invite: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy {
            return;
        }
        let (client, id) = (account.read(cx).client().clone(), invite.to_owned());
        let joined = cx.background_spawn(async move {
            join(&client, |client| {
                let vault = client.accept_invite(&id)?;
                Ok(Joined { vault, key: None })
            })
            .map_err(|error| {
                refusal(&error, || {
                    let invites = client.invites().unwrap_or_default();
                    invites
                        .iter()
                        .any(|invite| invite.id == id && !invite.accepted)
                })
            })
        });
        let account = account.clone();
        let done = |this: &mut Self, joined, window: &mut Window, cx: &mut Context<Self>| {
            this.open_joined(account, joined, window, cx);
        };
        self.work(Some(invite.to_owned()), joined, done, window, cx);
    }

    /// Asks for the password when the vault turns out to be private.
    fn open_joined(
        &mut self,
        account: Entity<SyncAccount>,
        joined: (RemoteVault, Result<bool>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (vault, Err(Error::KeysLocked)) = joined else {
            return self.did_join(account, joined, cx);
        };
        let keys = open_keys(&account, window, cx);
        let client = account.read(cx).client().clone();
        self.is_busy = true;
        self.task = cx.spawn(async move |this, cx| {
            let can_open = match keys.await {
                true => {
                    let id = vault.id.clone();
                    let key = cx.background_spawn(async move { client.vault_key(&id) });
                    key.await.map(|key| matches!(key, VaultKeyAccess::Open(_)))
                }
                false => Err(Error::KeysLocked),
            };
            this.update(cx, |this, cx| {
                this.is_busy = false;
                this.did_join(account, (vault, can_open), cx);
                cx.notify();
            })
            .ok();
        });
    }

    fn did_join(
        &mut self,
        account: Entity<SyncAccount>,
        (vault, can_open): (RemoteVault, Result<bool>),
        cx: &mut Context<Self>,
    ) {
        let server = account.read(cx).server().clone();
        let open = VaultSync::open_with(&server, &vault.id, cx);
        let is_here = !open.is_empty() || self.here.contains(&(server, vault.id.clone()));
        self._resumed.clear();
        if !matches!(can_open, Ok(true)) {
            const WAIT_HERE: Text = tr!(
                "Its notes are on this computer and sync again after the owner or an admin gives \
                 you access. That happens by itself while one of them has Pitaya open."
            );
            const WAIT: Text = tr!(
                "You can download it after the owner or an admin gives you access. That happens \
                 by itself while one of them has Pitaya open."
            );
            let wait = if is_here { WAIT_HERE } else { WAIT };
            let text = match &can_open {
                Err(Error::KeysLocked) => {
                    tr!("It is a private vault, so it opens after you enter your password.")
                        .to_string()
                }
                Err(error) => {
                    log::warn!("a vault was joined and does not open: {error}");
                    tr!("It does not open yet: {error}. {wait}")
                }
                Ok(_) => wait.to_string(),
            };
            self._resumed.extend(open.iter().map(|sync| {
                cx.observe(sync, |this, sync, cx| {
                    if sync.read(cx).is_running() {
                        this.waits_for_key = None;
                        cx.notify();
                    }
                })
            }));
            self.waits_for_key = Some((vault_name(&vault.name), text.into()));
        }
        for sync in open {
            sync.update(cx, VaultSync::sync_now);
        }
        self.ask(&account, true, cx);
        cx.emit(JoinedVault {
            account,
            vault,
            can_open: matches!(can_open, Ok(true)),
            is_here,
        });
    }

    fn decline(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let answer = confirm(
            tr!("Decline this invitation?"),
            tr!(
                "The server tells the person who invited you. To join later, you need another \
                 invitation."
            ),
            tr!("Decline"),
            window,
            cx,
        );
        let link = self.link.as_ref();
        let Some((invite, account)) = link.and_then(|link| {
            let account = link.account.clone()?;
            Some((link.invite.clone(), account))
        }) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            if !answer.await {
                return;
            }
            this.update_in(cx, |this, window, cx| {
                let is_same = this.link.as_ref().is_some_and(|link| link.invite == invite);
                if !is_same || this.is_busy {
                    return;
                }
                let client = account.read(cx).client().clone();
                let token = invite.secrets.token.clone();
                let declined = cx.background_spawn(async move {
                    client
                        .decline_invite(&token)
                        .map_err(|error| invite_problem(&error))
                });
                let done = move |this: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
                    WaitingInvite::set(None, cx);
                    this.ask(&account, true, cx);
                };
                this.work(None, declined, done, window, cx);
            })
            .ok();
        })
        .detach();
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

    /// Someone who is not signed in does it right here.
    fn prepare_sign_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &mut self.link else {
            return;
        };
        let account = link.account.as_ref();
        let is_needed = matches!(link.preview, Some(Ok(_)))
            && account
                .is_some_and(|account| *account.read(cx).state() == crate::AccountState::SignedOut);
        if !is_needed {
            link.sign_in = None;
        } else if link.sign_in.is_none() {
            let account = account.cloned();
            link.sign_in = account
                .map(|account| cx.new(|cx| BrowserSignInView::of_account(account, window, cx)));
        }
    }

    fn typed_row(&self, cx: &Context<Self>) -> SettingsRow {
        let is_empty = self.typed.read(cx).text(cx).trim().is_empty();
        let show = Self::press(cx, |this, _, cx| this.use_typed(cx));
        field(
            "vaults.invite-link",
            tr!("Invitation Link"),
            self.typed.clone(),
        )
        .description(tr!("Paste a link to see what it invites you to"))
        .problem(self.typed_problem.clone())
        .child(button(
            "vaults.show-invite",
            tr!("Show Invitation"),
            false,
            is_empty,
            show,
        ))
    }

    fn received_row(
        &self,
        account: &Entity<SyncAccount>,
        invite: &VaultInvite,
        cx: &Context<Self>,
    ) -> SettingsRow {
        let name = vault_name(&invite.vault_name);
        let problem = self.problem.as_ref();
        let problem = problem.filter(|(id, _)| id.as_ref() == Some(&invite.id));
        let (account, id) = (account.clone(), invite.id.clone());
        let mut text = about(
            invite.inviter_name.as_deref(),
            invite.role,
            invite.expires_at.as_deref(),
            account.read(cx).server(),
            cx,
        );
        let known = account.read(cx);
        if let Some(email) = known.email()
            && signed_in_beside(&account, cx).len() > 1
        {
            text.push_str(" · ");
            text.push_str(&tr!("for {email}"));
        }
        let accept = Self::press(cx, move |this, window, cx| {
            this.accept(&account, &id, window, cx);
        });
        SettingsRow::new(format!("vaults.invite-{}", invite.id), name.clone())
            .description(text)
            .problem(problem.map(|(_, problem)| problem.clone()))
            .child(button(
                format!("vaults.accept-{name}"),
                tr!("Accept"),
                true,
                self.is_busy,
                accept,
            ))
    }

    fn unconfirmed_row(&self, received: &Received, cx: &Context<Self>) -> Option<SettingsRow> {
        let email = received.unconfirmed.as_ref()?;
        let account = received.account.clone();
        let again = Self::press(cx, move |this, _, cx| this.confirm_again(&account, cx));
        let id = format!("vaults.unconfirmed-{}", received.account.read(cx).key());
        let row = SettingsRow::new(id, tr!("There may be invitations for you"));
        let (text, problem) = match &received.confirmation {
            Confirmation::Sent => (tr!("The link is on its way to {email}."), None),
            state => (
                tr!("To see them here, confirm {email}: open the link in the email that you got."),
                match state {
                    Confirmation::Failed(problem) => Some(problem.clone()),
                    _ => None,
                },
            ),
        };
        Some(row.description(text).problem(problem).child(button(
            "vaults.confirm-again",
            tr!("Send Link Again"),
            false,
            matches!(received.confirmation, Confirmation::Asking { .. }),
            again,
        )))
    }

    fn link_rows(&self, link: &Opened, cx: &Context<Self>) -> Vec<SettingsRow> {
        let ignore = |label| {
            let ignore = |_: &mut Window, cx: &mut App| WaitingInvite::set(None, cx);
            button("vaults.ignore-invite", label, false, self.is_busy, ignore)
        };
        let row = |title: SharedString| SettingsRow::new("vaults.invite", title);
        let Some(account) = &link.account else {
            let asks = link.invite.asks(cx);
            let text = match (&link.invite.server, &asks) {
                (Some(server), _) => tr!(
                    "It is from {server}. Pitaya asks that server about it only when you go on. \
                     Do that only if you know the server."
                ),
                (None, Some(official)) => tr!(
                    "The link does not say which server it is from. If you go on, Pitaya asks \
                     {official}. If it is from another one, paste the whole address of the \
                     invitation instead."
                ),
                (None, None) => tr!(
                    "The link does not say which server it is from. Paste the whole address of \
                     the invitation instead."
                )
                .to_string(),
            };
            let go_on = Self::press(cx, |this, _, cx| this.go_on(cx));
            let go_on =
                asks.map(|_| button("vaults.open-invite", tr!("Go On"), true, false, go_on));
            return vec![
                row(tr!("You opened an invitation").into()).description(text),
                buttons(
                    "vaults.invite-row",
                    None,
                    [ignore(tr!("Ignore"))].into_iter().chain(go_on),
                ),
            ];
        };
        let preview = match &link.preview {
            None => {
                let wait = Spinner::new("vaults.invite-wait", tr!("Loading the invitation"));
                return vec![row(tr!("Invitation").into()).child(wait)];
            }
            Some(Err(problem)) => {
                let retry = Self::press(cx, |this, _, cx| this.go_on(cx));
                return vec![
                    row(tr!("The invitation cannot be shown").into())
                        .problem(Some(problem.clone()))
                        .child(ignore(tr!("Close")))
                        .child(button(
                            "vaults.retry-invite",
                            tr!("Try Again"),
                            false,
                            false,
                            retry,
                        )),
                ];
            }
            Some(Ok(preview)) => preview,
        };
        let this = cx.weak_entity();
        let choose = move |account: &Entity<SyncAccount>, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                if let Some(link) = &mut this.link {
                    link.account = Some(account.clone());
                }
                this.problem = None;
                cx.notify();
            })
            .ok();
        };
        let accounts = signed_in_beside(account, cx);
        let id = "vaults.invite-account";
        let choice = account_choice(id, tr!("Join As"), accounts, account, choose, cx);
        let choice = choice.map(|choice| SettingsRow::new(id, tr!("Join As")).child(choice));
        let account = account.read(cx);
        let mut text = about(
            preview.inviter_name.as_deref(),
            preview.role,
            preview.expires_at.as_deref(),
            account.server(),
            cx,
        );
        if link.invite.secrets.key.is_none() {
            text.push('\n');
            text.push_str(
                tr!(
                    "The link comes without the key of the notes, so a member has to give you \
                     access after you join."
                )
                .as_str(),
            );
        }
        let signed_in = account.signed_in();
        let joins_as = match signed_in {
            Some(_) if choice.is_some() => None,
            Some(account) => Some(tr!("You join as {email}.", email = account.email)),
            None => Some(tr!("Sign in below to accept it.").to_string()),
        };
        if let Some(joins_as) = joins_as {
            text.push('\n');
            text.push_str(&joins_as);
        }
        let problem = self.problem.as_ref();
        let problem = problem.filter(|(id, _)| id.is_none());
        let problem = problem.map(|(_, problem)| problem);
        let decline = Self::press(cx, Self::decline);
        let accept = Self::press(cx, |this, window, cx| this.accept_link(window, cx));
        let actions = [
            ignore(tr!("Not Now")),
            button(
                "vaults.decline-invite",
                tr!("Decline…"),
                false,
                self.is_busy,
                decline,
            ),
            button(
                "vaults.accept-invite",
                tr!("Accept"),
                true,
                self.is_busy || signed_in.is_none() || account.is_busy(),
                accept,
            ),
        ];
        [row(vault_name(&preview.vault_name)).description(text)]
            .into_iter()
            .chain(choice)
            .chain([buttons("vaults.invite-row", problem, actions)])
            .collect()
    }
}

impl Render for Invitations {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare_sign_in(window, cx);
        let link = self.link.as_ref();
        let section = SettingsSection::new(tr!("Invitations"));
        let section = match link {
            Some(link) => section.children(self.link_rows(link, cx)),
            None => section.child(self.typed_row(cx)),
        };
        let section = section.children(self.waits_for_key.as_ref().map(|(name, text)| {
            SettingsRow::new("vaults.waits-for-key", tr!("You joined “{name}”"))
                .description(text.clone())
        }));
        let received = self.received.iter().flat_map(|received| {
            let invites = received.invites.iter();
            let invites = invites
                .filter(|invite| !link.is_some_and(|link| link.shows(&received.account, invite)));
            let rows = invites.map(|invite| self.received_row(&received.account, invite, cx));
            let problem = received.problem.clone().map(|problem| {
                let key = received.account.read(cx).key();
                SettingsRow::new(
                    format!("vaults.invites-of-{key}"),
                    tr!("The invitations did not load"),
                )
                .problem(Some(problem))
            });
            let unconfirmed = self.unconfirmed_row(received, cx);
            let unconfirmed = unconfirmed.filter(|_| link.is_none());
            rows.chain(problem).chain(unconfirmed).collect::<Vec<_>>()
        });
        let section = section.children(received);
        let has_received = self.received.iter().any(|known| !known.invites.is_empty());
        let section = if has_received {
            section.footer(tr!(
                "To decline an invitation, open the link that came with it."
            ))
        } else {
            section
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(12.))
            .child(section)
            .children(link.and_then(|link| link.sign_in.clone()))
    }
}
