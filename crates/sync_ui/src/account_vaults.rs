use std::{
    fs, io,
    path::{Path, PathBuf},
};

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window, div,
};
use language::{Text, tr};
use rustc_hash::{FxHashMap, FxHashSet};
use settings::Field;
use settings_ui::{
    KnownVaults, LocalVaults, SettingsPages, SettingsRow, SettingsSection, VaultsSync,
    active_vault, open_settings,
};
use sync::{
    Role, UserId, VaultId,
    wire::{EncryptionMode, RemoteVault},
};
use sync_client::{AccountEvent, Client, Error as ServerError, ServerUrl, VaultKeyAccess};
use sync_engine::link::{self, Link, LinkError, Server};
use thiserror::Error;
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, ControlSize, IconName, MenuItem,
    Popover, Spinner, TextField, TextFieldEvent, rems_from_px, show_alert,
};
use vault::{FileName, Vault};
use workspace::{AppStore, Shell};

use crate::{
    AccountNews, AccountState, SyncAccount, SyncServices, VaultSync,
    account_lists::{AccountLists, Answer, Group, Listed},
    form::{button, buttons, confirm, field, role_name},
    invitations::{Invitations, JoinedVault},
    new_vault::NewVault,
    page::PAGE,
    sentence,
    start::{Way, way_into},
    team_page_id,
    vault_choice::is_empty,
};

pub(crate) fn register(cx: &mut App) {
    let sync = VaultsSync {
        state,
        stop,
        page: |local, window, cx| cx.new(|cx| AccountVaults::new(local, window, cx)).into(),
        create: NewVault::open,
    };
    KnownVaults::set_sync(sync, cx);
}

/// How the vault in a folder syncs.
fn state(folder: &Path) -> Option<SharedString> {
    let link = link::read_folder(folder);
    let link = link.inspect_err(|error| log::warn!("{}: {error}", folder.display()));
    let link = link.ok().filter(|link| link.vault.is_some())?;
    Some(match link.server {
        _ if !link.is_enabled => tr!("Sync is off").into(),
        Server::Official => tr!("Sync is on").into(),
        Server::SelfHosted(url) => tr!("Syncs with {url}").into(),
    })
}

/// Asks, and ends the link of a vault that may be open or not.
fn stop(folder: PathBuf, window: &mut Window, cx: &mut App) {
    let answer = confirm(
        tr!("Stop syncing this vault?"),
        tr!("Every file stays, here and on the server. You can connect them again later."),
        tr!("Stop Syncing"),
        window,
        cx,
    );
    cx.spawn(async move |cx| {
        if !answer.await {
            return;
        }
        let stopped = cx.update(|cx| match open_sync(&folder, cx) {
            Some(sync) => sync.update(cx, |sync, cx| sync.change_link(link::unlink, cx)),
            None => {
                let folder = folder.clone();
                let stopped = cx.background_spawn(async move {
                    let (vault, _events) = Vault::open(&folder)?;
                    link::unlink(&vault)
                });
                cx.background_spawn(async move {
                    stopped.await.map_err(|error: LinkError| sentence(&error))
                })
            }
        });
        let problem = stopped.await.err();
        cx.update(|cx| KnownVaults::report(&folder, problem, cx));
    })
    .detach();
}

fn open_sync(folder: &Path, cx: &mut App) -> Option<Entity<VaultSync>> {
    let shells = cx.windows().into_iter();
    let shells = shells.filter_map(|window| window.downcast::<Shell>());
    let vaults = shells.filter_map(|shell| {
        let workspace = shell.read(cx).ok()?.workspace()?.read(cx);
        Some(workspace.vault().clone())
    });
    let open = vaults
        .collect::<Vec<_>>()
        .into_iter()
        .find(|open| open.read(cx).vault().location() == folder)?;
    Some(VaultSync::of(&open, cx))
}

/// The page with the vaults of this computer and of its accounts, by whom they belong to.
pub struct AccountVaults {
    local: Entity<LocalVaults>,
    lists: Entity<AccountLists>,
    deleting: Option<Deleting>,
    task: Task<()>,
    invitations: Entity<Invitations>,
    /// What the servers tell while the page shows.
    news: Vec<(Entity<AccountNews>, Subscription)>,
    _changes: [Subscription; 3],
}

/// A vault that is deleted when the person wrote its name.
struct Deleting {
    account: Entity<SyncAccount>,
    vault: VaultId,
    name: SharedString,
    typed: Entity<TextField>,
    _typing: Subscription,
}

#[derive(Debug, Error)]
pub(crate) enum DownloadError {
    #[error("{}", tr!("nobody can open the notes of this vault any more, because its key is lost"))]
    KeyLost,
    #[error("{}", tr!("a member has to give you access first"))]
    WaitingForKey,
    #[error("{}", tr!("a file or folder with this name is there already. Choose another name"))]
    Taken,
    #[error("{}", tr!("the folder cannot be made: {error}", error = .0))]
    Folder(io::Error),
    #[error(transparent)]
    Link(#[from] LinkError),
}

impl From<ServerError> for DownloadError {
    fn from(error: ServerError) -> Self {
        Self::Link(error.into())
    }
}

impl From<vault::Error> for DownloadError {
    fn from(error: vault::Error) -> Self {
        Self::Link(error.into())
    }
}

/// Why a vault cannot be downloaded.
pub const WAITING: Text = tr!("Waits until a member gives you access");
pub const LOST: Text = tr!("Nobody has the key that opens it");

const UNTITLED: Text = tr!("Untitled Vault");

pub(crate) fn name_of(vault: &RemoteVault) -> SharedString {
    match vault.name.trim() {
        "" => UNTITLED.into(),
        name => name.to_owned().into(),
    }
}

/// A name that a folder can have on every system. Another person may have chosen that of the vault.
pub(crate) fn folder_name(vault: &RemoteVault) -> String {
    const LONGEST: usize = 80;
    let name = name_of(vault).replace(
        |character: char| character.is_control() || r#"<>:"/\|?*"#.contains(character),
        "-",
    );
    let name: String = name
        .trim_start_matches(['.', ' '])
        .chars()
        .take(LONGEST)
        .collect();
    let name = FileName::parse(name.trim_end_matches(['.', ' ']));
    name.map_or_else(|_| UNTITLED.to_string(), |name| name.as_str().to_owned())
}

/// A folder of this computer that belongs to a vault of a server.
#[derive(Clone, Debug)]
pub(crate) struct LinkedFolder {
    pub path: PathBuf,
    /// Whose it is, when the folder says so.
    pub person: Option<UserId>,
}

pub(crate) type LinkedFolders = FxHashMap<(ServerUrl, VaultId), LinkedFolder>;

pub(crate) fn folders_here(cx: &App) -> Task<LinkedFolders> {
    let links = links_of(|_| true, cx);
    cx.background_spawn(async move { links.await.into_iter().collect() })
}

/// Another folder of this computer that syncs the vault of `folder`.
pub(crate) fn other_that_syncs(
    folder: &Path,
    vault: (ServerUrl, VaultId),
    cx: &App,
) -> Task<Option<PathBuf>> {
    let links = links_of(|link| link.is_enabled, cx);
    let folder = folder.to_owned();
    cx.background_spawn(async move {
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        let folder = real(&folder);
        let mut links = links.await.into_iter();
        let other = links.find(|(known, other)| *known == vault && real(&other.path) != folder);
        other.map(|(_, other)| other.path)
    })
}

/// The same without the folders where sync is off.
pub(crate) fn folders_that_sync(cx: &App) -> Task<LinkedFolders> {
    let links = links_of(|link| link.is_enabled, cx);
    cx.background_spawn(async move { links.await.into_iter().collect() })
}

fn links_of(
    counts: fn(&Link) -> bool,
    cx: &App,
) -> Task<Vec<((ServerUrl, VaultId), LinkedFolder)>> {
    let vaults = AppStore::state(cx).vaults.iter();
    let folders: Vec<_> = vaults.map(|vault| vault.path.clone()).collect();
    let official = cx.global::<SyncServices>().official.clone();
    cx.background_spawn(async move {
        let links = folders.into_iter().filter_map(|folder| {
            let link = link::read_folder(&folder);
            let link = link.inspect_err(|error| log::warn!("{}: {error}", folder.display()));
            let link = link.ok().filter(counts)?;
            let server = match link.server {
                Server::Official => official.clone()?,
                Server::SelfHosted(url) => url,
            };
            let folder = LinkedFolder {
                path: folder,
                person: link.person,
            };
            Some(((server, link.vault?), folder))
        });
        links.collect()
    })
}

/// Makes the folder only when the vault can be opened, and only where nothing is.
pub(crate) fn download(
    client: &Client,
    server: &Server,
    remote: &RemoteVault,
    folder: &Path,
) -> Result<(), DownloadError> {
    match client.vault_key_of(remote)? {
        VaultKeyAccess::Open(_) | VaultKeyAccess::Unset => {}
        VaultKeyAccess::Waiting => return Err(DownloadError::WaitingForKey),
        VaultKeyAccess::Lost => return Err(DownloadError::KeyLost),
    }
    fs::create_dir(folder).map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => DownloadError::Taken,
        _ => DownloadError::Folder(error),
    })?;
    let joined = join(client, server, remote, folder);
    if joined.is_err()
        && let Err(error) =
            fs::remove_dir_all(folder.join(".pitaya")).and_then(|()| fs::remove_dir(folder))
    {
        log::warn!("{} stays: {error}", folder.display());
    }
    Ok(joined?)
}

fn join(
    client: &Client,
    server: &Server,
    remote: &RemoteVault,
    folder: &Path,
) -> Result<(), LinkError> {
    let (vault, _events) = Vault::open(folder)?;
    link::join(&vault, client, server, &remote.id).map(drop)
}

/// The accounts of the folders, as far as they are known. The first one of a server comes first,
/// because the others are found through it.
fn accounts_of(folders: &LinkedFolders, cx: &mut App) -> Vec<Entity<SyncAccount>> {
    let mut accounts = Vec::new();
    for ((server, _), folder) in folders {
        let first = SyncAccount::on(server, cx);
        let is_known = *first.read(cx).state() != AccountState::Unknown;
        accounts.push(first);
        if is_known {
            let person = folder.person.as_ref();
            accounts.push(SyncAccount::of_person(server, person, cx));
            accounts.extend(SyncAccount::all_on(server, cx));
        }
    }
    accounts
}

impl AccountVaults {
    fn new(local: Entity<LocalVaults>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let invitations = cx.new(|cx| Invitations::new(window, cx));
        let lists = AccountLists::of(cx);
        let changes = [
            cx.observe(&lists, |this, _, cx| this.follow_lists(cx)),
            cx.observe(&local, |_, _, cx| cx.notify()),
            cx.subscribe_in(&invitations, window, |this, _, joined, window, cx| {
                this.follow_joined(joined, window, cx);
            }),
        ];
        lists.update(cx, AccountLists::refresh);
        let mut this = Self {
            local,
            lists,
            deleting: None,
            task: Task::ready(()),
            invitations,
            news: Vec::new(),
            _changes: changes,
        };
        this.follow_lists(cx);
        this
    }

    fn follow_lists(&mut self, cx: &mut Context<Self>) {
        cx.notify();
        let folders = self.lists.read(cx).here.clone().unwrap_or_default();
        let accounts = accounts_of(&folders, cx);
        let lists = self.lists.read(cx);
        let here: FxHashSet<_> = lists
            .here
            .iter()
            .flatten()
            .map(|(id, _)| id.clone())
            .collect();
        let known: Vec<_> = lists
            .accounts
            .iter()
            .map(|known| known.account.clone())
            .collect();
        for account in accounts {
            if !known.contains(&account) {
                self.lists.update(cx, |lists, cx| lists.add(&account, cx));
            }
        }
        self.invitations
            .update(cx, |invitations, _| invitations.here = here);
        for account in known.into_iter().skip(self.news.len()) {
            self.invitations
                .update(cx, |invitations, cx| invitations.follow(&account, cx));
            let news = SyncAccount::news(&account, cx);
            let heard = cx.subscribe(&news, move |this, _, event, cx| {
                if matches!(event, AccountEvent::InvitesChanged | AccountEvent::Reset) {
                    this.invitations
                        .update(cx, |invitations, cx| invitations.ask(&account, true, cx));
                }
                this.ask(&account, cx);
            });
            self.news.push((news, heard));
        }
    }

    /// Asks the server for the vaults again.
    fn ask(&self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        self.lists
            .update(cx, |lists, cx| lists.ask(account, true, cx));
    }

    /// Offers the notes of a vault that the person joined just now.
    fn follow_joined(&mut self, joined: &JoinedVault, window: &mut Window, cx: &mut Context<Self>) {
        self.lists
            .update(cx, |lists, cx| lists.add(&joined.account, cx));
        self.ask(&joined.account, cx);
        if !joined.can_open || joined.is_here {
            return;
        }
        let alert = Alert {
            title: tr!("You joined “{vault}”", vault = name_of(&joined.vault)).into(),
            message: tr!(
                "Its notes can come to a new folder on this computer. You can also do that \
                 later, from this page."
            )
            .into(),
            buttons: vec![
                AlertButton {
                    label: tr!("Download…").into(),
                    role: ButtonRole::Default,
                },
                AlertButton {
                    label: tr!("Later").into(),
                    role: ButtonRole::Cancel,
                },
            ],
        };
        let answer = show_alert(&alert, window, cx);
        let (account, vault) = (joined.account.clone(), joined.vault.clone());
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Some(0) {
                this.update_in(cx, |this, window, cx| {
                    this.download(&account, &vault, window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn download(
        &mut self,
        account: &Entity<SyncAccount>,
        remote: &RemoteVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.deleting = None;
        AccountLists::download(&self.lists, account, remote, window, cx);
    }

    fn leave(
        &mut self,
        account: &Entity<SyncAccount>,
        remote: &RemoteVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = confirm(
            tr!("Leave “{remote}”?", remote = name_of(remote)),
            tr!("It stays there for the other members. You need a new invitation to come back."),
            tr!("Leave Vault"),
            window,
            cx,
        );
        let (account, id) = (account.clone(), remote.id.clone());
        self.deleting = None;
        self.task = cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            let left = this.update(cx, |this, cx| {
                this.set_busy(&id, tr!("Leaving"), cx);
                account.read(cx).leave_vault(id.clone(), cx)
            });
            let Ok(left) = left else {
                return;
            };
            let left = left.await;
            this.update(cx, |this, cx| {
                this.finish(&id, left.err().as_ref().map(sentence), cx);
                this.ask(&account, cx);
            })
            .ok();
        });
        cx.notify();
    }

    fn ask_for_name(
        &mut self,
        account: &Entity<SyncAccount>,
        remote: &RemoteVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let typed = cx.new(|cx| TextField::new(tr!("Name of the Vault"), window, cx));
        let typing = cx.subscribe(&typed, |this, _, event, cx| match event {
            TextFieldEvent::Changed => cx.notify(),
            TextFieldEvent::Submitted => this.delete(cx),
            TextFieldEvent::Cancelled => this.keep(cx),
            TextFieldEvent::Blurred => {}
        });
        self.deleting = Some(Deleting {
            account: account.clone(),
            vault: remote.id.clone(),
            name: name_of(remote),
            typed,
            _typing: typing,
        });
        cx.notify();
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.deleting = None;
        cx.notify();
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        let Some(deleting) = self.deleting.take_if(|deleting| deleting.is_named(cx)) else {
            return;
        };
        let account = deleting.account;
        let id = deleting.vault;
        self.set_busy(&id, tr!("Deleting"), cx);
        let deleted = account.read(cx).delete_vault(id.clone(), cx);
        self.task = cx.spawn(async move |this, cx| {
            let deleted = deleted.await;
            this.update(cx, |this, cx| {
                this.finish(&id, deleted.err().as_ref().map(sentence), cx);
                this.ask(&account, cx);
            })
            .ok();
        });
    }

    fn set_busy(&self, vault: &VaultId, what: Text, cx: &mut Context<Self>) {
        self.lists
            .update(cx, |lists, cx| lists.set_busy(vault, what, cx));
    }

    fn finish(&self, vault: &VaultId, problem: Option<SharedString>, cx: &mut Context<Self>) {
        self.lists
            .update(cx, |lists, cx| lists.finish(vault, problem, cx));
    }

    fn row(
        &self,
        account: &Entity<SyncAccount>,
        remote: &RemoteVault,
        cx: &Context<Self>,
    ) -> SettingsRow {
        let (id, name) = (&remote.id, name_of(remote));
        let known = account.read(cx);
        let server = known.server();
        let whose = email_beside_others(known, cx);
        let is_official = cx.global::<SyncServices>().official.as_ref() == Some(server);
        let obstacle = match way_into(remote) {
            Some(Way::Wait) => Some(WAITING),
            Some(Way::Lost) => Some(LOST),
            Some(Way::Download) | None => None,
        };
        let state = obstacle
            .unwrap_or(tr!("Not on this computer yet"))
            .to_string();
        let facts = [state]
            .into_iter()
            .chain(facts_of(remote))
            .chain(is_empty(remote).then(|| tr!("Nothing in it yet").to_string()))
            .chain((!is_official).then(|| server.to_string()))
            .chain(whose);
        let facts: Vec<_> = facts.collect();
        let lists = self.lists.read(cx);
        let row = SettingsRow::new(format!("vaults.remote-{id}"), name.clone())
            .icon(IconName::Cloud)
            .description(facts.join(" · "))
            .problem(lists.problem_of(id).cloned());
        if let Some((_, what)) = lists.busy.as_ref().filter(|(vault, _)| vault == id) {
            return row.child(Spinner::new(format!("vaults.busy-{id}"), *what));
        }
        let is_busy = lists.is_busy();
        let this = cx.weak_entity();
        let start = {
            let (this, account, remote) = (this.clone(), account.clone(), remote.clone());
            move |window: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.download(&account, &remote, window, cx);
                })
                .ok();
            }
        };
        let more = Button::icon_only(
            format!("vaults.more-{id}"),
            IconName::MoreHorizontal,
            tr!("More for {name}"),
        )
        .disabled(is_busy);
        let (account, remote) = (account.clone(), remote.clone());
        let is_owner = remote.role == Role::Owner;
        let menu = Popover::menu(more, move |menu, _, _| {
            let this = this.clone();
            let (account, remote) = (account.clone(), remote.clone());
            menu.item(if is_owner {
                MenuItem::new(tr!("Delete from Server…"), move |window, cx| {
                    this.update(cx, |this, cx| {
                        this.ask_for_name(&account, &remote, window, cx);
                    })
                    .ok();
                })
            } else {
                MenuItem::new(tr!("Leave Vault…"), move |window, cx| {
                    this.update(cx, |this, cx| this.leave(&account, &remote, window, cx))
                        .ok();
                })
            })
        });
        let download = format!("vaults.download-{name}");
        let download = button(download, tr!("Download…"), false, is_busy, start);
        row.children(obstacle.is_none().then_some(download)).child(
            div()
                .debug_selector(|| format!("vaults.more-{name}"))
                .child(menu),
        )
    }

    fn deletion(
        &self,
        account: &Entity<SyncAccount>,
        vault: &VaultId,
        cx: &Context<Self>,
    ) -> Vec<SettingsRow> {
        let deleting = self.deleting.as_ref();
        let Some(deleting) =
            deleting.filter(|deleting| deleting.vault == *vault && deleting.account == *account)
        else {
            return Vec::new();
        };
        let press = |act: fn(&mut Self, &mut Context<Self>)| {
            let this = cx.weak_entity();
            move |_: &mut Window, cx: &mut App| {
                this.update(cx, act).ok();
            }
        };
        let what = tr!(
            "This deletes “{name}” and its history on the server for everyone. It cannot be \
             undone. Folders on computers stay. Write the name of the vault to go on.",
            name = deleting.name
        );
        vec![
            field(
                "vaults.delete-name",
                tr!("Delete from Server"),
                deleting.typed.clone(),
            )
            .description(what),
            buttons(
                "vaults.delete-row",
                None,
                [
                    button(
                        "vaults.keep",
                        tr!("Cancel"),
                        false,
                        false,
                        press(Self::keep),
                    ),
                    button(
                        "vaults.delete",
                        tr!("Delete for Everyone"),
                        true,
                        !deleting.is_named(cx),
                        press(Self::delete),
                    ),
                ],
            ),
        ]
    }

    /// What keeps the vaults of an account from the page.
    fn account_row(&self, listed: &Listed, cx: &Context<Self>) -> Option<SettingsRow> {
        let account = listed.account.read(cx);
        let server = account.server();
        let key = account.key();
        let state = |text: Text| SettingsRow::new(format!("vaults.at-{key}"), text);
        match (account.state(), &listed.vaults) {
            (AccountState::Failed(problem), _) => {
                Some(state(tr!("The account cannot be read")).problem(Some(problem.clone())))
            }
            (AccountState::SignedOut, _) => {
                let mut folders = self.lists.read(cx).here.iter().flatten();
                let has_folders = folders.any(|((known, _), folder)| {
                    known == server && account.has_folders_of(folder.person.as_ref())
                });
                if !has_folders && !SyncAccount::all_on(server, cx).is_empty() {
                    return None;
                }
                let whose = account.email().map_or(server.to_string(), str::to_owned);
                let row = state(tr!("Signed out")).description(whose);
                let has_page = active_vault(cx).is_some();
                Some(if has_page {
                    row.child(button(
                        "vaults.sign-in",
                        tr!("Sign In…"),
                        false,
                        false,
                        |_, cx| {
                            cx.defer(|cx| open_settings(Some(PAGE), cx));
                        },
                    ))
                } else {
                    row.description(tr!("Open a vault and sign in from its Sync settings"))
                })
            }
            (_, Answer::Failed(problem)) => {
                let (this, account) = (cx.weak_entity(), listed.account.clone());
                let retry = move |_: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        this.ask(&account, cx);
                        this.invitations
                            .update(cx, |invitations, cx| invitations.ask(&account, true, cx));
                    })
                    .ok();
                };
                let row = state(tr!("The vaults did not load")).problem(Some(problem.clone()));
                Some(row.child(button(
                    "vaults.retry",
                    tr!("Try Again"),
                    false,
                    false,
                    retry,
                )))
            }
            (_, Answer::Known(_)) => None,
            _ => Some(state(tr!("Vaults on the server")).child(Spinner::new(
                format!("vaults.wait-{key}"),
                tr!("Loading the vaults"),
            ))),
        }
    }

    /// The vaults by whom they belong to. The own ones come first, with those that never synced.
    fn sections(&self, cx: &Context<Self>) -> Vec<SettingsSection> {
        let (local, lists) = (self.local.read(cx), self.lists.read(cx));
        let groups = lists.groups(cx);
        let (own, others) = groups.map_or((None, Vec::new()), |groups| {
            (Some(groups.own), groups.others)
        });
        let here = |folder: &PathBuf| {
            let remote = lists.remote_of(folder, cx);
            let facts = remote.into_iter().flat_map(|(account, vault)| {
                let whose = email_beside_others(account.read(cx), cx);
                facts_of(vault).chain(whose)
            });
            let facts: Vec<_> = facts.collect();
            local.row(folder, &facts, cx)
        };
        let elsewhere = |group: &Group| -> Vec<SettingsRow> {
            let rows = group.elsewhere.iter().flat_map(|(account, vault)| {
                let row = self.row(account, vault, cx);
                [row]
                    .into_iter()
                    .chain(self.deletion(account, &vault.id, cx))
            });
            rows.collect()
        };
        let is_grouped = |folder: &PathBuf| {
            let mut grouped = others.iter().flat_map(|group| &group.here);
            grouped.any(|known| known == folder)
        };
        let folders = LocalVaults::folders(cx);
        let own_elsewhere: Vec<_> = own.iter().flat_map(elsewhere).collect();
        let is_plain = own_elsewhere.is_empty() && others.is_empty();
        let title = match is_plain {
            true => Field::LocalVaults.info().section,
            false => tr!("Yours"),
        };
        let own = SettingsSection::new(title)
            .action(LocalVaults::ways(cx))
            .children(
                folders
                    .iter()
                    .filter(|folder| !is_grouped(folder))
                    .filter_map(here),
            )
            .children(own_elsewhere);
        let others = others.iter().map(|group| {
            let section = SettingsSection::new(group.title.clone())
                .children(
                    folders
                        .iter()
                        .filter(|folder| group.here.contains(folder))
                        .filter_map(here),
                )
                .children(elsewhere(group));
            let page = group.team.as_ref().map(team_page_id);
            match page.filter(|page| SettingsPages::has(page, cx)) {
                Some(page) => section.action(
                    Button::new(SharedString::from(format!("see {page}")), tr!("See Team"))
                        .variant(ButtonVariant::Ghost)
                        .size(ControlSize::Small)
                        .on_click(move |_, _, cx| {
                            let page = page.clone();
                            cx.defer(move |cx| open_settings(Some(&page), cx));
                        }),
                ),
                None => section,
            }
        });
        [own].into_iter().chain(others).collect()
    }

    fn first_row(cx: &Context<Self>) -> SettingsRow {
        let row = SettingsRow::new(Field::RemoteVaults.info().id, tr!("Vaults in your account"));
        let Some(official) = cx.global::<SyncServices>().official.clone() else {
            return row.description(tr!("Sign in from the Sync settings of a vault to see them"));
        };
        let this = cx.weak_entity();
        let show = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                let account = SyncAccount::on(&official, cx);
                this.lists.update(cx, |lists, cx| lists.add(&account, cx));
            })
            .ok();
        };
        row.description(tr!("Asks the server which vaults you can download"))
            .child(button(
                "vaults.show",
                tr!("Show Vaults"),
                false,
                false,
                show,
            ))
    }
}

/// Whose a vault is, where the server has several accounts of this computer.
fn email_beside_others(account: &SyncAccount, cx: &App) -> Option<String> {
    let has_others = SyncAccount::all_on(account.server(), cx).len() > 1;
    let email = account.email().filter(|_| has_others)?;
    Some(email.to_owned())
}

/// What sets a vault of an account apart from the others.
fn facts_of(remote: &RemoteVault) -> impl Iterator<Item = String> + use<> {
    let is_private = remote.encryption_mode == EncryptionMode::EndToEnd;
    let role = (remote.role != Role::Owner).then(|| role_name(remote.role).to_string());
    let people = remote.member_count.filter(|count| *count > 1);
    let people = people.map(|count| tr!("{count} members"));
    let private = is_private.then(|| tr!("Private").to_string());
    [private, role, people].into_iter().flatten()
}

impl Deleting {
    fn is_named(&self, cx: &App) -> bool {
        *self.typed.read(cx).text(cx).trim() == *self.name
    }
}

impl Render for AccountVaults {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lists = self.lists.read(cx);
        let accounts = SettingsSection::new(Field::RemoteVaults.info().section);
        let states = lists.accounts.iter();
        let states: Vec<_> = states
            .filter_map(|listed| self.account_row(listed, cx))
            .collect();
        let accounts = match lists.accounts.is_empty() {
            true => Some(accounts.child(Self::first_row(cx))),
            false => (!states.is_empty()).then(|| accounts.children(states)),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(20.))
            .children(self.sections(cx))
            .children(accounts)
            .child(self.invitations.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_vault_of_someone_else_never_names_a_folder_that_a_system_refuses() {
        for (name, folder) in [
            ("Notes", "Notes"),
            ("..", UNTITLED.as_str()),
            ("  ", UNTITLED.as_str()),
            ("../../etc", "-..-etc"),
            ("con", UNTITLED.as_str()),
            ("Ideas: what now?", "Ideas- what now-"),
            ("Ends. ", "Ends"),
        ] {
            let vault = serde_json::json!({ "id": "1", "name": name, "role": "editor" });
            let vault = sync::wire::parse_vault(vault.to_string().as_bytes()).unwrap();
            assert_eq!(folder_name(&vault), folder, "{name:?}");
        }
    }
}
