use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, Global, SharedString, Task, WeakEntity};
use rustc_hash::FxHashMap;
use secrets::Secret;
use sync::{
    RecoveryKey, UserId, VaultId,
    wire::{PublicTemplate, RemoteVault, TemplateKind},
};
use sync_client::{
    Account, AccountSlot, Client, ClientOptions, Error, KnownAccount, Result, ServerUrl,
    SharedPageLink, TemplateSlug,
};

use crate::{AccountNews, SyncServices, sentence};

const LONGEST_WAIT_TO_CLOSE: Duration = Duration::from_secs(1);

/// An account of this computer on one server. The vaults of its person share it.
pub struct SyncAccount {
    client: Client,
    state: AccountState,
    /// What the list of accounts says about it, unless it is the first one.
    known: Option<KnownAccount>,
    /// Who was signed in here when their account was deleted.
    deleted: Option<UserId>,
    /// Why the other accounts of the server are not known. Only the first one asks for them.
    others_problem: Option<SharedString>,
    /// Shown once. It stays here until the person says that it is written down.
    new_recovery_key: Option<RecoveryKey>,
    is_busy: bool,
    pub(crate) news: WeakEntity<AccountNews>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AccountState {
    /// The keychain was not asked yet.
    #[default]
    Unknown,
    SignedOut,
    SignedIn(Account),
    /// The keychain cannot be read.
    Failed(SharedString),
}

#[derive(Default)]
struct Accounts(FxHashMap<ServerUrl, OnServer>);

struct OnServer {
    first: Entity<SyncAccount>,
    /// The others, in the order in which this computer came to know them.
    others: Vec<(UserId, Entity<SyncAccount>)>,
}

impl Global for Accounts {}

fn new_client(server: &ServerUrl, slot: AccountSlot, cx: &App) -> Client {
    let services = cx.global::<SyncServices>().clone();
    let options = ClientOptions {
        server: server.clone(),
        device: services.device,
        transport: services.transport,
        secrets: services.secrets,
        clock: services.clock,
    };
    Client::with_slot(options, slot)
}

/// What the keychain says about an account.
struct Read {
    account: Result<Option<Account>>,
    deleted: Option<UserId>,
    /// Only for the first account.
    others: Option<Result<Vec<KnownAccount>>>,
}

fn read(client: &Client) -> Read {
    let account = client.account();
    if let Err(error) = client.list_account() {
        log::warn!("an account is not in the list of accounts: {error}");
    }
    let is_first = *client.slot() == AccountSlot::First;
    Read {
        account,
        deleted: client
            .deleted_account()
            .ok()
            .flatten()
            .map(|deleted| deleted.user_id),
        others: is_first.then(|| client.other_accounts()),
    }
}

impl OnServer {
    fn all(&self) -> impl Iterator<Item = &Entity<SyncAccount>> {
        [&self.first]
            .into_iter()
            .chain(self.others.iter().map(|(_, account)| account))
    }
}

impl SyncAccount {
    /// The first account of a server. It is the only one for most people, and stands for the server
    /// where no account is needed.
    pub fn on(server: &ServerUrl, cx: &mut App) -> Entity<Self> {
        if let Some(known) = cx.default_global::<Accounts>().0.get(server) {
            return known.first.clone();
        }
        let first = Self::new(server, AccountSlot::First, cx);
        let known = OnServer {
            first: first.clone(),
            others: Vec::new(),
        };
        let accounts = &mut cx.default_global::<Accounts>().0;
        accounts.insert(server.clone(), known);
        first
    }

    /// The account that a folder syncs with. One that names no person belongs to the first account.
    /// Any other belongs to that person alone, also while they are signed out.
    pub fn of_person(server: &ServerUrl, person: Option<&UserId>, cx: &mut App) -> Entity<Self> {
        let first = Self::on(server, cx);
        match person {
            Some(person) if !first.read(cx).is_of(person) => Self::other(server, person, cx),
            _ => first,
        }
    }

    fn other(server: &ServerUrl, person: &UserId, cx: &mut App) -> Entity<Self> {
        let accounts = &cx.default_global::<Accounts>().0;
        let others = accounts.get(server).into_iter();
        let mut others = others.flat_map(|known| &known.others);
        if let Some((_, account)) = others.find(|(user, _)| user == person) {
            return account.clone();
        }
        let account = Self::new(server, AccountSlot::Of(person.clone()), cx);
        if let Some(known) = cx.default_global::<Accounts>().0.get_mut(server) {
            known.others.push((person.clone(), account.clone()));
        }
        account
    }

    fn new(server: &ServerUrl, slot: AccountSlot, cx: &mut App) -> Entity<Self> {
        let client = new_client(server, slot, cx);
        cx.new(|cx| {
            // GPUI gives the task of a handler only 200 ms, less than a slow server takes.
            cx.on_app_quit(|this: &mut Self, _| {
                this.client.close(LONGEST_WAIT_TO_CLOSE);
                async {}
            })
            .detach();
            Self {
                client,
                state: AccountState::Unknown,
                known: None,
                deleted: None,
                others_problem: None,
                new_recovery_key: None,
                is_busy: false,
                news: WeakEntity::new_invalid(),
            }
        })
    }

    /// The accounts that the keychain was asked for already.
    pub(crate) fn in_use(cx: &App) -> Vec<Entity<Self>> {
        let accounts = cx.try_global::<Accounts>().into_iter();
        let accounts = accounts.flat_map(|accounts| accounts.0.values());
        let accounts = accounts.flat_map(OnServer::all);
        let in_use = accounts.filter(|account| account.read(cx).state != AccountState::Unknown);
        in_use.cloned().collect()
    }

    /// The accounts of a server that the person can choose from. One that signed out is not among
    /// them, unless its session ended without the person.
    pub fn all_on(server: &ServerUrl, cx: &App) -> Vec<Entity<Self>> {
        let accounts = cx.try_global::<Accounts>();
        let known = accounts.and_then(|accounts| accounts.0.get(server));
        let accounts = known.into_iter().flat_map(OnServer::all);
        let accounts = accounts.filter(|account| {
            let account = account.read(cx);
            account.signed_in().is_some()
                || account.known.is_some()
                || account.is_first() && matches!(account.state, AccountState::Failed(_))
        });
        accounts.cloned().collect()
    }

    /// The account for something that belongs to nobody yet: the first one, unless only another one
    /// is signed in.
    pub fn any_on(server: &ServerUrl, cx: &mut App) -> Entity<Self> {
        let first = Self::on(server, cx);
        if first.read(cx).state != AccountState::SignedOut {
            return first;
        }
        let mut accounts = Self::all_on(server, cx).into_iter();
        let signed_in = accounts.find(|account| account.read(cx).signed_in().is_some());
        signed_in.unwrap_or(first)
    }

    /// Follows a sign-in that was for no account in particular.
    pub(crate) fn follow_new(server: &ServerUrl, account: &Account, cx: &mut App) -> Entity<Self> {
        let person = &account.user_id;
        let entity = Self::of_person(server, Some(person), cx);
        entity.update(cx, |this, cx| {
            if !this.is_first() {
                this.known = Some(KnownAccount {
                    user_id: person.clone(),
                    email: account.email.clone(),
                });
                this.act(
                    |client| {
                        client.read_again();
                        Ok(())
                    },
                    |_, ()| {},
                    cx,
                )
                .detach();
            }
        });
        entity
    }

    /// The client that signs in to one more account of the server.
    pub(crate) fn client_for_new(server: &ServerUrl, cx: &App) -> Client {
        new_client(server, AccountSlot::New, cx)
    }

    /// Takes what the list in the keychain says about the other accounts.
    fn follow_others(&mut self, others: Result<Vec<KnownAccount>>, cx: &mut Context<Self>) {
        let others = match others {
            Ok(others) => others,
            Err(error) => {
                self.others_problem = Some(sentence(&error));
                return;
            }
        };
        self.others_problem = None;
        let (server, own) = (self.server().clone(), self.signed_in().cloned());
        for known in others {
            let other = Self::other(&server, &known.user_id, cx);
            let is_own = own.as_ref().is_some_and(|own| own.user_id == known.user_id);
            other.update(cx, |other, cx| {
                other.known = Some(known);
                match is_own {
                    // The same person twice would stay signed in after they sign out.
                    true => other.sign_out(cx).detach(),
                    false => other.load(cx),
                }
                cx.notify();
            });
        }
    }

    pub fn is_first(&self) -> bool {
        *self.client.slot() == AccountSlot::First
    }

    /// Whether a folder of this person, or one that names nobody, syncs with the account. While both
    /// say so for one person, it is the first account.
    pub(crate) fn has_folders_of(&self, person: Option<&UserId>) -> bool {
        match (person, self.client.slot()) {
            (None, slot) => *slot == AccountSlot::First,
            (Some(person), AccountSlot::Of(own)) => person == own,
            (Some(person), _) => self.is_of(person),
        }
    }

    /// Sets it apart from the other accounts in the ids of a page.
    pub(crate) fn key(&self) -> String {
        match self.client.slot() {
            AccountSlot::Of(person) => format!("{}-{person}", self.server()),
            _ => self.server().to_string(),
        }
    }

    fn is_of(&self, person: &UserId) -> bool {
        self.signed_in()
            .is_some_and(|account| account.user_id == *person)
    }

    /// How the person tells it apart from the others of the server.
    pub fn email(&self) -> Option<&str> {
        let signed_in = self.signed_in().map(|account| &account.email);
        let known = self.known.as_ref().map(|known| &known.email);
        signed_in.or(known).map(String::as_str)
    }

    pub(crate) fn others_problem(&self) -> Option<&SharedString> {
        self.others_problem.as_ref()
    }

    pub fn state(&self) -> &AccountState {
        &self.state
    }

    pub fn signed_in(&self) -> Option<&Account> {
        match &self.state {
            AccountState::SignedIn(account) => Some(account),
            _ => None,
        }
    }

    pub fn server(&self) -> &ServerUrl {
        self.client.server()
    }

    pub fn is_busy(&self) -> bool {
        self.is_busy
    }

    pub fn new_recovery_key(&self) -> Option<&RecoveryKey> {
        self.new_recovery_key.as_ref()
    }

    pub fn recovery_key_is_saved(&mut self, cx: &mut Context<Self>) {
        self.new_recovery_key = None;
        cx.notify();
    }

    /// Finds out whether a sync server answers at the address.
    pub(crate) fn check_server(&self, cx: &App) -> Task<Result<()>> {
        let client = self.client.clone();
        cx.background_spawn(async move { client.capabilities().map(drop) })
    }

    pub fn client(&self) -> &Client {
        &self.client
    }

    /// Asks the keychain who is signed in, the first time.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        if self.state == AccountState::Unknown && !self.is_busy {
            self.reload(cx);
        }
    }

    /// Looks again, such as after the server ended the session.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if !self.is_first() {
            // Its person may be the first account, which a locked keychain did not say.
            let first = Self::on(self.server(), cx);
            cx.defer(move |cx| {
                if matches!(first.read(cx).state, AccountState::Failed(_)) {
                    first.update(cx, Self::reload);
                }
            });
        }
        self.act(|_| Ok(()), |_, ()| {}, cx).detach();
    }

    /// Who was signed in here when their account was deleted.
    pub(crate) fn deleted(&self) -> Option<&UserId> {
        self.deleted.as_ref()
    }

    fn keep_recovery_key(&mut self, key: Option<RecoveryKey>) {
        if key.is_some() {
            self.new_recovery_key = key;
        }
    }

    /// Opens the keys of the account on this computer.
    pub fn unlock(&mut self, typed: Secret, cx: &mut Context<Self>) -> Task<Result<()>> {
        self.act(
            move |client| client.unlock_keys_with(&typed),
            Self::keep_recovery_key,
            cx,
        )
    }

    /// Does something that also renews the profile, and follows the name and the email in it.
    pub(crate) fn ask_profile<R: Send + 'static>(
        &self,
        work: impl FnOnce(&Client) -> Result<R> + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<R>> {
        let client = self.client.clone();
        let work = cx.background_spawn(async move {
            let result = work(&client);
            (result, client.account())
        });
        cx.spawn(async move |this, cx| {
            let (result, account) = work.await;
            this.update(cx, |this, cx| {
                let AccountState::SignedIn(before) = &this.state else {
                    return;
                };
                this.state = match account {
                    Ok(Some(now)) if *before != now => AccountState::SignedIn(now),
                    Ok(None) => AccountState::SignedOut,
                    Ok(Some(_)) | Err(_) => return,
                };
                cx.notify();
            })
            .ok();
            result
        })
    }

    /// Opens the page of the server that changes the account, with the address that `find` gives.
    pub(crate) fn open_page(
        &self,
        find: fn(&Client) -> Result<String>,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        let page = self.ask_profile(find, cx);
        cx.spawn(async move |_, cx| {
            let page = page.await?;
            cx.update(|cx| cx.open_url(&page));
            Ok(())
        })
    }

    /// Signs out on this computer. The files stay.
    pub fn sign_out(&mut self, cx: &mut Context<Self>) -> Task<Result<()>> {
        self.new_recovery_key = None;
        let signed_out = self.act(|client| client.sign_out(false), |_, ()| {}, cx);
        cx.spawn(async move |this, cx| {
            let signed_out = signed_out.await;
            this.update(cx, |this, cx| {
                if this.state == AccountState::SignedOut {
                    this.known = None;
                    cx.notify();
                }
            })
            .ok();
            signed_out
        })
    }

    pub fn vaults(&self, cx: &App) -> Task<Result<Vec<RemoteVault>>> {
        let client = self.client.clone();
        cx.background_spawn(async move { client.vaults() })
    }

    /// The templates of the marketplace of this server. Asking needs no account, and tells the server
    /// nothing about one.
    pub fn public_templates(
        &self,
        kind: Option<TemplateKind>,
        query: String,
        cx: &App,
    ) -> Task<Result<Vec<PublicTemplate>>> {
        let client = self.client.clone();
        cx.background_spawn(async move { client.public_templates(kind, &query) })
    }

    /// A template of the marketplace or of a link, with its content.
    pub fn public_template(
        &self,
        slug: TemplateSlug,
        cx: &App,
    ) -> Task<Result<(PublicTemplate, Vec<u8>)>> {
        let client = self.client.clone();
        cx.background_spawn(async move { client.public_template(&slug) })
    }

    /// The page behind a public link. Asking needs no account.
    pub fn shared_page(&self, link: SharedPageLink, cx: &App) -> Task<Result<Vec<u8>>> {
        let client = self.client.clone();
        cx.background_spawn(async move { client.shared_page(&link) })
    }

    /// Deletes a vault on the server, for every member.
    pub(crate) fn delete_vault(&self, vault: VaultId, cx: &App) -> Task<Result<()>> {
        let client = self.client.clone();
        cx.background_spawn(async move { client.delete_vault(&vault) })
    }

    /// Gives up the membership of a vault.
    pub(crate) fn leave_vault(&self, vault: VaultId, cx: &App) -> Task<Result<()>> {
        let client = self.client.clone();
        let user = self.signed_in().map(|account| account.user_id.clone());
        cx.background_spawn(
            async move { client.remove_member(&vault, &user.ok_or(Error::SignedOut)?) },
        )
    }

    /// Does something with the account and finds out who is signed in after it, also when it
    /// failed.
    fn act<R: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Client) -> Result<R> + Send + 'static,
        done: impl FnOnce(&mut Self, R) + 'static,
        cx: &mut Context<Self>,
    ) -> Task<Result<()>> {
        self.is_busy = true;
        cx.notify();
        let client = self.client.clone();
        let work = cx.background_spawn(async move {
            let result = work(&client);
            (result, read(&client))
        });
        cx.spawn(async move |this, cx| {
            let (result, read) = work.await;
            let finished = this.update(cx, |this, cx| {
                this.is_busy = false;
                this.deleted = read.deleted;
                this.state = match read.account {
                    Ok(Some(account)) => AccountState::SignedIn(account),
                    Ok(None) => AccountState::SignedOut,
                    Err(error) => AccountState::Failed(sentence(&error)),
                };
                if let Some(others) = read.others {
                    this.follow_others(others, cx);
                }
                cx.notify();
                result.map(|result| done(this, result))
            });
            finished.unwrap_or(Err(Error::SignedOut))
        })
    }
}
