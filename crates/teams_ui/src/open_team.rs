use std::{collections::VecDeque, sync::Arc};

use gpui::{App, AppContext, Context, Entity, Image, SharedString, Subscription, Task};
use language::tr;
use rustc_hash::FxHashMap;
use sync::{
    TeamId, UserId,
    wire::{Capabilities, EncryptionMode, Team, TeamInvite, TeamMember, TeamRole, TeamVault},
};
use sync_client::{AccountEvent, Client, Error, Result};
use sync_ui::{AccountLists, AccountNews, SyncAccount, read_photo};

use crate::{Teams, name_of, problem};

/// What the server knows about a team.
#[derive(Clone, Debug)]
pub struct Details {
    pub server: Capabilities,
    pub team: Team,
    pub members: Vec<TeamMember>,
    /// The vaults that the person may see, each with its people for a manager.
    pub vaults: Vec<TeamVault>,
    /// The invitations that nobody answered yet, for a manager.
    pub invites: Vec<TeamInvite>,
}

impl Details {
    fn read(client: &Client, id: &TeamId) -> Result<Self> {
        let server = client.capabilities()?;
        let mut teams = client.teams()?.items.into_iter();
        let team = teams.find(|team| team.id == *id).ok_or(Error::NotFound)?;
        let is_manager = team.role.is_manager();
        Ok(Self {
            members: client.team_members(id)?.items,
            vaults: match is_manager {
                true => client.team_vaults_with_members(id)?.items,
                false => client.team_vaults(id)?.items,
            },
            invites: match is_manager {
                true => client.sent_team_invites(id)?.items,
                false => Vec::new(),
            },
            server,
            team,
        })
    }

    pub fn is_owner(&self) -> bool {
        self.team.role == TeamRole::Owner
    }

    pub fn is_manager(&self) -> bool {
        self.team.role.is_manager()
    }

    pub fn member(&self, id: &UserId) -> Option<&TeamMember> {
        self.members.iter().find(|member| member.user_id == *id)
    }

    pub(crate) fn owner_name(&self) -> SharedString {
        self.member(&self.team.owner_id)
            .map_or(tr!("the owner of the team").into(), name_of)
    }

    /// Whether the person may change the access of someone who has it. Only the owner decides about
    /// those who manage the team.
    pub(crate) fn may_change(&self, member: &UserId, own: &UserId) -> bool {
        let role = self.member(member).map(|member| member.role);
        self.is_owner() || member == own || !role.is_some_and(TeamRole::is_manager)
    }
}

pub(crate) fn is_private(vault: &TeamVault) -> bool {
    vault.encryption_mode == EncryptionMode::EndToEnd
}

type Change = Box<dyn FnOnce(&mut OpenTeam, &mut Context<OpenTeam>)>;

/// A team that a page shows. Its dialogs change it here, one change at a time.
pub struct OpenTeam {
    account: Entity<SyncAccount>,
    id: TeamId,
    own: UserId,
    details: Option<Details>,
    /// Why the last change or reading did not work.
    problem: Option<SharedString>,
    /// The pictures by their path on the server, also those that did not arrive.
    pictures: FxHashMap<String, Option<Arc<Image>>>,
    reading: Task<()>,
    /// Whether the server told of a change while one of this person ran.
    is_stale: bool,
    _news: (Entity<AccountNews>, Subscription),
    running: Option<Task<()>>,
    /// What the page changes once the running change ends.
    waiting: VecDeque<Change>,
}

impl OpenTeam {
    pub(crate) fn new(
        account: Entity<SyncAccount>,
        id: TeamId,
        own: UserId,
        cx: &mut Context<Self>,
    ) -> Self {
        let news = SyncAccount::news(&account, cx);
        let heard = cx.subscribe(&news, |this, _, event, cx| match event {
            AccountEvent::TeamChanged(team) if *team == this.id => this.read_again(cx),
            AccountEvent::Reset => this.read(cx),
            _ => {}
        });
        let mut this = Self {
            account,
            id,
            own,
            details: None,
            problem: None,
            pictures: FxHashMap::default(),
            reading: Task::ready(()),
            is_stale: false,
            _news: (news, heard),
            running: None,
            waiting: VecDeque::new(),
        };
        this.read(cx);
        this
    }

    pub fn details(&self) -> Option<&Details> {
        self.details.as_ref()
    }

    pub fn account(&self) -> &Entity<SyncAccount> {
        &self.account
    }

    pub fn id(&self) -> &TeamId {
        &self.id
    }

    /// The user id of the person.
    pub fn own(&self) -> &UserId {
        &self.own
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref()
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn picture(&self, path: Option<&String>) -> Option<Arc<Image>> {
        self.pictures.get(path?)?.clone()
    }

    /// Asks the server for everything again.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        if !self.is_running() {
            self.problem = None;
        }
        self.read_again(cx);
    }

    /// Like [`OpenTeam::read`], and keeps saying why the last change did not work.
    fn read_again(&mut self, cx: &mut Context<Self>) {
        if self.is_running() {
            self.is_stale = true;
            return;
        }
        self.is_stale = false;
        let (client, id) = (self.account.read(cx).client().clone(), self.id.clone());
        let details = cx.background_spawn(async move { Details::read(&client, &id) });
        self.reading = cx.spawn(async move |this, cx| {
            let details = details.await;
            this.update(cx, |this, cx| {
                this.show(details, cx);
            })
            .ok();
        });
    }

    fn show(&mut self, details: Result<Details>, cx: &mut Context<Self>) {
        match details {
            Ok(details) => {
                self.details = Some(details);
                self.ask_pictures(cx);
                let account = self.account.clone();
                AccountLists::of(cx).update(cx, |lists, cx| lists.refresh_account(&account, cx));
            }
            Err(error) => self.problem = Some(problem(&error)),
        }
        cx.notify();
    }

    fn ask_pictures(&mut self, cx: &mut Context<Self>) {
        let Some(details) = &self.details else {
            return;
        };
        let people = details.members.iter().map(|member| &member.photo);
        let in_vaults = details.vaults.iter().flat_map(|vault| &vault.members);
        let in_vaults = in_vaults.flatten().map(|member| &member.photo);
        let paths = people.chain(in_vaults).chain([&details.team.image]);
        let new: Vec<_> = paths
            .flatten()
            .filter(|path| !self.pictures.contains_key(*path))
            .cloned()
            .collect();
        for path in new {
            self.pictures.insert(path.clone(), None);
            let (client, asked) = (self.account.read(cx).client().clone(), path.clone());
            let picture = cx.background_spawn(async move { read_photo(&client, &asked) });
            cx.spawn(async move |this, cx| {
                let picture = picture.await;
                this.update(cx, |this, cx| {
                    this.pictures.insert(path, picture);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    /// Changes something, reads the team again, and gives the answer to `then`. It does nothing
    /// while another change runs.
    pub(crate) fn change<R: Send + 'static>(
        &mut self,
        change: impl FnOnce(&Client, &TeamId) -> R + Send + 'static,
        then: impl FnOnce(R, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.is_running() {
            return;
        }
        let (client, id) = (self.account.read(cx).client().clone(), self.id.clone());
        let changed = cx.background_spawn(async move {
            let changed = change(&client, &id);
            (changed, Details::read(&client, &id))
        });
        self.reading = Task::ready(());
        self.problem = None;
        self.running = Some(cx.spawn(async move |this, cx| {
            let (changed, details) = changed.await;
            let account = this.update(cx, |this, cx| {
                this.running = None;
                match details {
                    // After the person left, there is nothing to read.
                    Err(Error::NotFound | Error::NoAccess(_)) => cx.notify(),
                    details => this.show(details, cx),
                }
                this.account.clone()
            });
            let Ok(account) = account else {
                return;
            };
            cx.update(|cx| {
                then(changed, cx);
                Teams::global(cx).update(cx, |teams, cx| teams.ask(&account, cx));
            });
            this.update(cx, Self::go_on).ok();
        }));
        cx.notify();
    }

    fn go_on(&mut self, cx: &mut Context<Self>) {
        if self.is_running() {
            return;
        }
        if let Some(change) = self.waiting.pop_front() {
            let problem = self.problem.take();
            change(self, cx);
            self.problem = problem;
        } else if self.is_stale {
            self.read_again(cx);
        }
    }

    /// Changes something that a page shows, which also says what went wrong. It waits for the
    /// change that runs.
    pub(crate) fn apply(
        &mut self,
        change: impl FnOnce(&Client, &TeamId) -> Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.is_running() {
            let change = Box::new(|this: &mut Self, cx: &mut Context<Self>| this.apply(change, cx));
            self.waiting.push_back(change);
            return;
        }
        let this = cx.weak_entity();
        let then = move |changed: Result<()>, cx: &mut App| {
            if let Err(error) = changed {
                this.update(cx, |this, cx| this.fail(problem(&error), cx))
                    .ok();
            }
        };
        self.change(change, then, cx);
    }

    pub(crate) fn fail(&mut self, problem: SharedString, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        cx.notify();
    }
}
