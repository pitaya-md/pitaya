//! The vaults of the accounts of this computer, which the Vaults page and the menu of the vault's
//! name share.

use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

use gpui::{App, AppContext, Context, Entity, Global, SharedString, Subscription, Task, Window};
use language::{Text, tr};
use onboarding::usual_place;
use settings::Page;
use settings_ui::{KnownVaults, VaultElsewhere, VaultGroup, VaultGroups, open_settings_and};
use sync::{
    Role, TeamId, VaultId,
    wire::{EncryptionMode, RemoteVault, Team},
};
use workspace::open_vault;

use crate::{
    SyncAccount,
    account_vaults::{LinkedFolders, download, folder_name, folders_here, name_of},
    existing_vaults::teams_of,
    sentence,
    services::server_at,
    start::{Way, way_into},
    unlock::open_keys,
};

/// Making it asks no server and no keychain while no vault of the list ever synced.
pub struct AccountLists {
    pub(crate) accounts: Vec<Listed>,
    /// The folders of this computer that belong to a vault. Nothing before they were read.
    pub(crate) here: Option<LinkedFolders>,
    /// The vault that something happens to, and what.
    pub(crate) busy: Option<(VaultId, Text)>,
    pub(crate) problem: Option<(VaultId, SharedString)>,
    looking: Task<()>,
    _known: Subscription,
}

/// Where a vault of an account is, as seen from this computer.
#[derive(Clone, Debug)]
pub enum VaultPlace {
    /// Its folder.
    Here(PathBuf),
    Elsewhere(RemoteVault),
    /// A member has to give access first.
    Waiting,
    /// Nobody has the key that opens it.
    Lost,
    /// What happens to it now.
    Busy(Text),
}

pub(crate) struct Listed {
    pub account: Entity<SyncAccount>,
    pub vaults: Answer,
    /// Their names only label the list, so one that is missing here still has its vaults there.
    teams: Vec<Team>,
    asking: Task<()>,
    _changes: Subscription,
}

pub(crate) enum Answer {
    NotAsked,
    Asked,
    Known(Vec<RemoteVault>),
    Failed(SharedString),
}

/// Vaults that belong together. The own ones have no folders in it, because a folder that belongs
/// to no account is the person's too.
pub(crate) struct Group {
    pub title: SharedString,
    pub team: Option<TeamId>,
    pub here: Vec<PathBuf>,
    pub elsewhere: Vec<(Entity<SyncAccount>, RemoteVault)>,
}

impl Group {
    fn new(title: impl Into<SharedString>, team: Option<TeamId>) -> Self {
        Self {
            title: title.into(),
            team,
            here: Vec::new(),
            elsewhere: Vec::new(),
        }
    }

    fn add(&mut self, account: &Entity<SyncAccount>, vault: &RemoteVault, here: Option<&PathBuf>) {
        match here {
            Some(folder) => self.here.push(folder.clone()),
            None => self.elsewhere.push((account.clone(), vault.clone())),
        }
    }
}

pub(crate) struct Groups {
    pub own: Group,
    /// Those of each team, then what other people share.
    pub others: Vec<Group>,
}

struct Shared(Entity<AccountLists>);

impl Global for Shared {}

impl AccountLists {
    pub fn of(cx: &mut App) -> Entity<Self> {
        if let Some(shared) = cx.try_global::<Shared>() {
            return shared.0.clone();
        }
        let lists = cx.new(|cx| {
            let mut this = Self {
                accounts: Vec::new(),
                here: None,
                busy: None,
                problem: None,
                looking: Task::ready(()),
                _known: cx.observe_global::<KnownVaults>(Self::look),
            };
            this.look(cx);
            this
        });
        cx.observe(&lists, |lists, cx| Self::publish(&lists, cx))
            .detach();
        cx.set_global(Shared(lists.clone()));
        lists
    }

    /// Reads which vaults the folders of this computer belong to.
    fn look(&mut self, cx: &mut Context<Self>) {
        let here = folders_here(cx);
        self.looking = cx.spawn(async move |this, cx| {
            let here = here.await;
            this.update(cx, |this, cx| {
                this.here = Some(here);
                cx.notify();
            })
            .ok();
        });
    }

    /// Asks every account of this computer for its vaults again.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let known: Vec<_> = self
            .accounts
            .iter()
            .map(|listed| listed.account.clone())
            .collect();
        for account in known {
            self.ask(&account, true, cx);
        }
        for account in SyncAccount::in_use(cx) {
            self.add(&account, cx);
        }
    }

    pub(crate) fn add(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        if self.accounts.iter().any(|known| known.account == *account) {
            return;
        }
        let changes = cx.observe(account, |this, account, cx| this.ask(&account, false, cx));
        self.accounts.push(Listed {
            account: account.clone(),
            vaults: Answer::NotAsked,
            teams: Vec::new(),
            asking: Task::ready(()),
            _changes: changes,
        });
        account.update(cx, SyncAccount::load);
        self.ask(account, false, cx);
    }

    /// Asks for the vaults of an account unless this one is known already.
    pub(crate) fn learn(
        &mut self,
        account: &Entity<SyncAccount>,
        vault: &VaultId,
        cx: &mut Context<Self>,
    ) {
        self.add(account, cx);
        let mut accounts = self.accounts.iter();
        let listed = accounts.find(|listed| listed.account == *account);
        let is_missing = listed.is_some_and(|listed| match &listed.vaults {
            Answer::Known(vaults) => vaults.iter().all(|known| known.id != *vault),
            Answer::NotAsked | Answer::Asked | Answer::Failed(_) => false,
        });
        if is_missing {
            self.ask(account, true, cx);
        }
    }

    /// Asks the server for the vaults, once or again.
    pub(crate) fn ask(
        &mut self,
        account: &Entity<SyncAccount>,
        is_again: bool,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let mut listed = self.accounts.iter_mut();
        let Some(listed) = listed.find(|listed| listed.account == *account) else {
            return;
        };
        if account.read(cx).signed_in().is_none() {
            listed.vaults = Answer::NotAsked;
            listed.asking = Task::ready(());
            return;
        }
        if !is_again && !matches!(listed.vaults, Answer::NotAsked) {
            return;
        }
        if !matches!(listed.vaults, Answer::Known(_)) {
            listed.vaults = Answer::Asked;
        }
        let client = account.read(cx).client().clone();
        let vaults = cx.background_spawn(async move {
            let vaults = client.vaults_with_summary()?;
            let teams = teams_of(&client, &vaults);
            Ok::<_, sync_client::Error>((vaults, teams))
        });
        let account = account.clone();
        listed.asking = cx.spawn(async move |this, cx| {
            let vaults = vaults.await;
            this.update(cx, |this, cx| {
                let mut listed = this.accounts.iter_mut();
                if let Some(listed) = listed.find(|listed| listed.account == account) {
                    listed.vaults = match vaults {
                        Ok((vaults, teams)) => {
                            listed.teams = teams;
                            Answer::Known(vaults)
                        }
                        Err(error) => Answer::Failed(sentence(&error)),
                    };
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// Asks an account for its vaults again, also one that nobody asked before.
    pub fn refresh_account(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        if self.accounts.iter().any(|known| known.account == *account) {
            self.ask(account, true, cx);
        } else {
            self.add(account, cx);
        }
    }

    /// Nothing while it is not known, and for a vault that the account is not in.
    pub fn place_of(
        &self,
        account: &Entity<SyncAccount>,
        vault: &VaultId,
        cx: &App,
    ) -> Option<VaultPlace> {
        if let Some((_, what)) = self.busy.as_ref().filter(|(busy, _)| busy == vault) {
            return Some(VaultPlace::Busy(*what));
        }
        let server = account.read(cx).server().clone();
        if let Some(folder) = self.here.as_ref()?.get(&(server, vault.clone())) {
            return Some(VaultPlace::Here(folder.path.clone()));
        }
        let mut accounts = self.accounts.iter();
        let listed = accounts.find(|listed| listed.account == *account)?;
        let Answer::Known(vaults) = &listed.vaults else {
            return None;
        };
        let remote = vaults.iter().find(|known| known.id == *vault)?;
        Some(match way_into(remote) {
            Some(Way::Wait) => VaultPlace::Waiting,
            Some(Way::Lost) => VaultPlace::Lost,
            Some(Way::Download) | None => VaultPlace::Elsewhere(remote.clone()),
        })
    }

    pub fn is_busy(&self) -> bool {
        self.busy.is_some()
    }

    /// Why the last thing that happened to a vault did not work.
    pub fn problem_of(&self, vault: &VaultId) -> Option<&SharedString> {
        let problem = self.problem.as_ref().filter(|(known, _)| known == vault);
        problem.map(|(_, problem)| problem)
    }

    /// What the server said about the vault in a folder, and the account that asked.
    pub(crate) fn remote_of(
        &self,
        folder: &Path,
        cx: &App,
    ) -> Option<(&Entity<SyncAccount>, &RemoteVault)> {
        let mut here = self.here.iter().flatten();
        let ((server, id), folder) = here.find(|(_, known)| known.path == folder)?;
        let mut accounts = self.accounts.iter();
        let listed = accounts.find(|listed| {
            let account = listed.account.read(cx);
            account.server() == server && account.has_folders_of(folder.person.as_ref())
        })?;
        let Answer::Known(vaults) = &listed.vaults else {
            return None;
        };
        let vault = vaults.iter().find(|vault| vault.id == *id)?;
        Some((&listed.account, vault))
    }

    /// Nothing before the folders of this computer were read.
    pub(crate) fn groups(&self, cx: &App) -> Option<Groups> {
        let here = self.here.as_ref()?;
        let mut own = Group::new(tr!("Yours"), None);
        let mut shared = Group::new(tr!("Shared with You"), None);
        let mut teams: Vec<Group> = Vec::new();
        for listed in &self.accounts {
            let Answer::Known(vaults) = &listed.vaults else {
                continue;
            };
            let account = listed.account.read(cx);
            let server = account.server();
            for vault in vaults {
                let folder = here.get(&(server.clone(), vault.id.clone()));
                if folder.is_some_and(|folder| !account.has_folders_of(folder.person.as_ref())) {
                    continue;
                }
                let group = match &vault.team_id {
                    Some(id) => {
                        let known = teams
                            .iter()
                            .position(|group| group.team.as_ref() == Some(id));
                        let place = known.unwrap_or_else(|| {
                            let team = listed.teams.iter().find(|team| team.id == *id);
                            let name = team.map_or(tr!("Team").as_str(), |team| &team.name);
                            let name = name.to_owned();
                            teams.push(Group::new(name, Some(id.clone())));
                            teams.len() - 1
                        });
                        &mut teams[place]
                    }
                    None if vault.role != Role::Owner => &mut shared,
                    None if folder.is_some() => continue,
                    None => &mut own,
                };
                group.add(&listed.account, vault, folder.map(|folder| &folder.path));
            }
        }
        let is_empty = |group: &Group| group.here.is_empty() && group.elsewhere.is_empty();
        let others = teams.into_iter().chain([shared]);
        Some(Groups {
            own,
            others: others.filter(|group| !is_empty(group)).collect(),
        })
    }

    /// Hands the groups to the menus.
    fn publish(this: &Entity<Self>, cx: &mut App) {
        let Some(Groups { mut own, others }) = this.read(cx).groups(cx) else {
            return;
        };
        own.title = tr!("In Your Account").into();
        let groups = [own].into_iter().chain(others).map(|group| {
            let elsewhere = group.elsewhere.into_iter();
            let elsewhere = elsewhere
                .filter(|(_, vault)| !matches!(way_into(vault), Some(Way::Wait | Way::Lost)))
                .map(|(account, vault)| VaultElsewhere {
                    name: name_of(&vault),
                    download: Rc::new({
                        let this = this.clone();
                        move |cx| {
                            let (this, account) = (this.clone(), account.clone());
                            let vault = vault.clone();
                            let start = move |window: &mut Window, cx: &mut App| {
                                Self::download(&this, &account, &vault, window, cx);
                            };
                            cx.defer(|cx| {
                                open_settings_and(Some(Page::Vaults.id()), start, cx);
                            });
                        }
                    }),
                });
            VaultGroup {
                title: group.title,
                here: group.here,
                elsewhere: elsewhere.collect(),
            }
        });
        let groups = groups.filter(|group| !group.here.is_empty() || !group.elsewhere.is_empty());
        cx.set_global(VaultGroups(groups.collect()));
    }

    /// Asks for a folder and brings a vault there. A private one needs the password before. The
    /// window is that of the settings.
    pub fn download(
        this: &Entity<Self>,
        account: &Entity<SyncAccount>,
        remote: &RemoteVault,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (this, account, remote) = (this.clone(), account.clone(), remote.clone());
        if remote.encryption_mode != EncryptionMode::EndToEnd {
            return this.update(cx, |this, cx| this.download_open(&account, remote, cx));
        }
        let keys = open_keys(&account, window, cx);
        cx.spawn(async move |cx| {
            if keys.await {
                this.update(cx, |this, cx| this.download_open(&account, remote, cx));
            }
        })
        .detach();
    }

    fn download_open(
        &mut self,
        account: &Entity<SyncAccount>,
        remote: RemoteVault,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_new_path(&usual_place(cx), Some(&folder_name(&remote)));
        let client = account.read(cx).client().clone();
        let server = server_at(client.server(), cx);
        self.problem = None;
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(folder))) = chosen.await else {
                return;
            };
            let id = remote.id.clone();
            this.update(cx, |this, cx| this.set_busy(&id, tr!("Downloading"), cx))
                .ok();
            let made = folder.clone();
            let done = cx
                .background_spawn(async move { download(&client, &server, &remote, &made) })
                .await;
            if let Err(error) = &done {
                log::error!("could not download a vault: {error}");
            }
            let problem = done.as_ref().err().map(sentence);
            this.update(cx, |this, cx| this.finish(&id, problem, cx))
                .ok();
            if done.is_ok() {
                cx.update(|cx| open_vault(folder, None, cx));
            }
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn set_busy(&mut self, vault: &VaultId, what: Text, cx: &mut Context<Self>) {
        self.busy = Some((vault.clone(), what));
        self.problem = None;
        cx.notify();
    }

    pub(crate) fn finish(
        &mut self,
        vault: &VaultId,
        problem: Option<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        self.problem = problem.map(|problem| (vault.clone(), problem));
        cx.notify();
    }
}
