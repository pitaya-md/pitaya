use gpui::{App, AppContext, Context, Entity, Global, Subscription, Task};
use language::tr;
use rustc_hash::{FxHashMap, FxHashSet};
use settings::Entry;
use settings_ui::{PageGroup, SettingsPage, SettingsPages, SettingsWindow, open_settings};
use sync::{
    TeamId, UserId,
    wire::{Capabilities, Team, TeamInvite},
};
use sync_client::{AccountEvent, Client, Result};
use sync_ui::{AccountNews, SyncAccount, team_page_id};
use ui::IconName;

use crate::{JoinPage, TeamLink, TeamPage};

pub(crate) const JOIN_PAGE: &str = "teams.join";

/// The teams of the accounts on this computer. Each has its own page in the settings.
///
/// It asks no server before the settings open.
#[derive(Default)]
pub struct Teams {
    accounts: Vec<Listed>,
    /// The page of each team, in the order of the list.
    pages: FxHashMap<TeamId, (Entity<SyncAccount>, SettingsPage)>,
    has_join_page: bool,
    is_wanted: bool,
    /// How many windows of the settings are open.
    windows: usize,
    /// The link that opened the app or that the person pasted, until they answer or ignore it.
    link: Option<TeamLink>,
    /// The team whose page shows as soon as it is there.
    entering: Option<TeamId>,
}

struct Listed {
    account: Entity<SyncAccount>,
    /// Whose answers these are.
    user: Option<UserId>,
    answer: Option<Answer>,
    asking: Task<()>,
    /// What the server tells while the settings are open.
    news: Option<(Entity<AccountNews>, Subscription)>,
    _changes: Subscription,
}

struct Answer {
    server: Capabilities,
    teams: Vec<Team>,
    invites: Vec<TeamInvite>,
}

struct GlobalTeams(Entity<Teams>);

impl Global for GlobalTeams {}

pub(crate) fn init(cx: &mut App) {
    let teams = cx.new(|_| Teams::default());
    cx.set_global(GlobalTeams(teams));
    cx.observe_new::<SyncAccount>(|_, _, cx| {
        let account = cx.entity();
        cx.defer(move |cx| {
            Teams::global(cx).update(cx, |teams, cx| teams.follow(account, cx));
        });
    })
    .detach();
    cx.observe_new::<SettingsWindow>(|_, window, cx| {
        cx.on_release(|_, cx| Teams::global(cx).update(cx, |teams, _| teams.close_window()))
            .detach();
        cx.defer(|cx| {
            Teams::global(cx).update(cx, |teams, _| teams.windows += 1);
            Teams::refresh(cx);
        });
        if let Some(window) = window {
            cx.observe_window_activation(window, |_, window, cx| {
                if window.is_window_active() {
                    cx.defer(Teams::refresh);
                }
            })
            .detach();
        }
    })
    .detach();
}

impl Answer {
    fn read(client: &Client) -> Result<Self> {
        let server = client.capabilities()?;
        let (teams, invites) = match server.teams {
            true => (client.teams()?.items, client.team_invites()?.items),
            false => (Vec::new(), Vec::new()),
        };
        Ok(Self {
            server,
            teams,
            invites,
        })
    }
}

impl Teams {
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalTeams>().0.clone()
    }

    fn refresh(cx: &mut App) {
        Self::global(cx).update(cx, |teams, cx| {
            teams.is_wanted = true;
            let accounts: Vec<_> = teams
                .accounts
                .iter()
                .map(|one| one.account.clone())
                .collect();
            for account in &accounts {
                teams.ask(account, cx);
            }
        });
    }

    fn close_window(&mut self) {
        self.windows = self.windows.saturating_sub(1);
        if self.windows == 0 {
            for listed in &mut self.accounts {
                listed.news = None;
            }
        }
    }

    fn follow(&mut self, account: Entity<SyncAccount>, cx: &mut Context<Self>) {
        let changes = cx.observe(&account, |teams, account, cx| {
            let user = user_of(&account, cx);
            let mut accounts = teams.accounts.iter();
            if accounts.any(|listed| listed.account == account && listed.user != user) {
                teams.ask(&account, cx);
            }
        });
        self.accounts.push(Listed {
            account: account.clone(),
            user: None,
            answer: None,
            asking: Task::ready(()),
            news: None,
            _changes: changes,
        });
        self.ask(&account, cx);
    }

    /// Asks the server for the teams of an account again.
    pub(crate) fn ask(&mut self, account: &Entity<SyncAccount>, cx: &mut Context<Self>) {
        let (is_wanted, has_window) = (self.is_wanted, self.windows > 0);
        let user = user_of(account, cx);
        let Some(listed) = self.listed(account) else {
            return;
        };
        if !is_wanted {
            return;
        }
        if listed.user != user {
            listed.user.clone_from(&user);
            listed.answer = None;
            listed.asking = Task::ready(());
        }
        if user.is_some() {
            if listed.news.is_none() && has_window {
                let news = SyncAccount::news(account, cx);
                let account = account.clone();
                let heard = cx.subscribe(&news, move |teams, _, _: &AccountEvent, cx| {
                    teams.ask(&account, cx);
                });
                listed.news = Some((news, heard));
            }
            let client = account.read(cx).client().clone();
            let answer = cx.background_spawn(async move { Answer::read(&client) });
            let account = account.clone();
            listed.asking = cx.spawn(async move |this, cx| {
                let answer = answer.await;
                this.update(cx, |this, cx| {
                    let listed = this.listed(&account);
                    match (answer, listed) {
                        (Ok(answer), Some(listed)) => listed.answer = Some(answer),
                        (Err(error), _) => log::warn!("cannot ask for the teams: {error}"),
                        _ => {}
                    }
                    this.show_pages(cx);
                })
                .ok();
            });
        }
        self.show_pages(cx);
    }

    fn listed(&mut self, account: &Entity<SyncAccount>) -> Option<&mut Listed> {
        let mut accounts = self.accounts.iter_mut();
        accounts.find(|listed| listed.account == *account)
    }

    fn answers(&self) -> impl Iterator<Item = (&Entity<SyncAccount>, &UserId, &Answer)> {
        self.accounts.iter().filter_map(|listed| {
            let (user, answer) = (listed.user.as_ref()?, listed.answer.as_ref()?);
            Some((&listed.account, user, answer))
        })
    }

    /// The accounts whose server knows teams.
    pub(crate) fn offering(&self) -> Vec<Entity<SyncAccount>> {
        let answers = self.answers().filter(|(.., answer)| answer.server.teams);
        answers.map(|(account, ..)| account.clone()).collect()
    }

    /// The invitations for the email of an account, which need no link.
    pub fn invites(&self) -> impl Iterator<Item = (&Entity<SyncAccount>, &TeamInvite)> {
        self.answers().flat_map(|(account, _, answer)| {
            let invites = answer.invites.iter();
            invites.map(move |invite| (account, invite))
        })
    }

    /// Whether the plan of the person says how much space there is.
    pub(crate) fn has_plans(&self, account: &Entity<SyncAccount>) -> bool {
        let mut answers = self.answers();
        answers.any(|(known, _, answer)| known == account && answer.server.plans)
    }

    pub(crate) fn link(&self) -> Option<&TeamLink> {
        self.link.as_ref()
    }

    pub(crate) fn set_link(&mut self, link: Option<TeamLink>, cx: &mut Context<Self>) {
        self.link = link;
        self.show_pages(cx);
    }

    /// Shows the page of a team that the person made or joined just now.
    pub(crate) fn enter(
        &mut self,
        account: &Entity<SyncAccount>,
        team: Team,
        cx: &mut Context<Self>,
    ) {
        self.entering = Some(team.id.clone());
        if let Some(answer) = self
            .listed(account)
            .and_then(|listed| listed.answer.as_mut())
        {
            answer.teams.retain(|known| known.id != team.id);
            answer.invites.retain(|invite| invite.team_id != team.id);
            answer.teams.push(team);
        }
        self.ask(account, cx);
    }

    /// Adds, renames and removes the pages of the settings, so that there is one for each team.
    fn show_pages(&mut self, cx: &mut Context<Self>) {
        let teams = self.answers().flat_map(|(account, user, answer)| {
            let teams = answer.teams.iter();
            teams.map(move |team| (account.clone(), user.clone(), team.clone()))
        });
        let mut teams: Vec<_> = teams.collect();
        let mut seen = FxHashSet::default();
        teams.retain(|(.., team)| seen.insert(team.id.clone()));
        let gone = self.pages.keys().filter(|id| {
            let mut teams = teams.iter();
            !teams.any(|(.., team)| team.id == **id)
        });
        let gone: Vec<_> = gone.cloned().collect();
        for id in &gone {
            self.pages.remove(id);
        }
        let gone: Vec<_> = gone.iter().map(team_page_id).collect();
        let mut changed = Vec::new();
        for (position, (account, user, team)) in teams.into_iter().enumerate() {
            let known = self.pages.get(&team.id);
            let known = known.filter(|(known, _)| *known == account);
            if known.is_some_and(|(_, page)| *page.title() == *team.name) {
                continue;
            }
            let page = match known {
                Some((_, page)) => page.clone().renamed(team.name),
                None => team_page(account.clone(), user, &team, position),
            };
            self.pages.insert(team.id, (account, page.clone()));
            changed.push(page);
        }
        let has_join_page = self.link.is_some() || !self.offering().is_empty();
        let removes_join_page = self.has_join_page && !has_join_page;
        if has_join_page && !self.has_join_page {
            changed.push(join_page());
        }
        self.has_join_page = has_join_page;
        if !changed.is_empty() {
            SettingsPages::register(changed, cx);
        }
        let gone = gone.iter().map(String::as_str);
        let gone: Vec<_> = gone.chain(removes_join_page.then_some(JOIN_PAGE)).collect();
        if !gone.is_empty() {
            SettingsPages::unregister(&gone, cx);
        }
        let entered = self.entering.take_if(|team| self.pages.contains_key(team));
        if let Some(team) = entered {
            cx.defer(move |cx| open_settings(Some(&team_page_id(&team)), cx));
        }
        cx.notify();
    }
}

fn user_of(account: &Entity<SyncAccount>, cx: &App) -> Option<UserId> {
    let account = account.read(cx).signed_in();
    account.map(|account| account.user_id.clone())
}

fn team_page(
    account: Entity<SyncAccount>,
    user: UserId,
    team: &Team,
    position: usize,
) -> SettingsPage {
    let id = team.id.clone();
    let page = SettingsPage::new(
        team_page_id(&id),
        team.name.clone(),
        IconName::Users,
        move |window, cx| {
            let (account, id, user) = (account.clone(), id.clone(), user.clone());
            cx.new(|cx| TeamPage::new(account, id, user, window, cx))
        },
    );
    page.group(PageGroup::Teams, position)
}

fn join_page() -> SettingsPage {
    let page = SettingsPage::new(
        JOIN_PAGE,
        tr!("Create or Join"),
        IconName::Plus,
        |window, cx| cx.new(|cx| JoinPage::new(window, cx)),
    );
    let entry = |id: &str, label: &str, description: &str| Entry {
        id: id.into(),
        section: tr!("Teams").into(),
        label: label.into(),
        description: description.into(),
        keywords: [tr!("team"), tr!("invitation"), tr!("people"), tr!("share")]
            .map(Into::into)
            .into(),
    };
    page.group(PageGroup::Teams, None)
        .heading(tr!("Create or Join a Team"))
        .entries(move |_| {
            vec![
                entry(
                    "teams.name",
                    tr!("New Team").as_str(),
                    tr!("One place for vaults with the same people").as_str(),
                ),
                entry(
                    "teams.typed",
                    tr!("Invitation Link").as_str(),
                    tr!("Joins a team").as_str(),
                ),
            ]
        })
}
