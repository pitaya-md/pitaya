use gpui::{
    App, AppContext, Context, Div, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Task, Window, div,
};
use language::tr;
use settings_ui::{SettingsRow, SettingsSection};
use sync::wire::{InvitedVault, Team, TeamInvite, TeamInvitePreview, TeamRole};
use sync_client::{Client, Error, Result, TeamInviteKey};
use sync_ui::{
    BrowserSignInView, SyncAccount, SyncServices, account_choice,
    dialog::press,
    form::{button, buttons, confirm, field, time},
    sentence, signed_in_beside,
};
use ui::{IconName, PopUpButton, TextField, TextFieldEvent, rems_from_px};

use crate::{TeamLink, Teams, code, problem, quoted, vault_name};

/// Where a person makes a team, or answers an invitation to one.
pub struct JoinPage {
    teams: Entity<Teams>,
    /// The invitation of a link.
    opened: Option<Opened>,
    name: Entity<TextField>,
    /// The account that the new team belongs to, among those whose server knows teams.
    account: usize,
    typed: Entity<TextField>,
    typed_problem: Option<SharedString>,
    problem: Option<(Asked, SharedString)>,
    running: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

/// What the last request was about, so that its problem shows there.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Asked {
    Create,
    Link,
    Invite(String),
}

struct Opened {
    link: TeamLink,
    /// Nothing until the server may be asked.
    account: Option<Entity<SyncAccount>>,
    /// Nothing while the server is asked.
    preview: Option<Result<TeamInvitePreview, SharedString>>,
    sign_in: Option<Entity<BrowserSignInView>>,
    asking: Task<()>,
    _changes: Option<Subscription>,
}

/// What a person reads when an invitation cannot be used.
fn invite_problem(error: &Error) -> SharedString {
    match (error, code(error)) {
        (Error::NotFound, _) => tr!("This invitation does not exist any more").into(),
        (_, Some("invite_expired")) => {
            tr!("This invitation has expired. Ask for another one").into()
        }
        (_, Some("already_exists")) => tr!("You are in this team already").into(),
        (_, Some("email_not_verified")) => tr!(
            "Confirm your email address on this server first, or use the link of the invitation"
        )
        .into(),
        _ => problem(error),
    }
}

/// Who invites, as what, and which vaults open with it.
fn about(
    inviter: Option<&str>,
    role: TeamRole,
    vaults: &[InvitedVault],
    expires_at: Option<&str>,
    keeps_space: bool,
) -> String {
    let inviter = inviter.map(str::trim).filter(|name| !name.is_empty());
    let invitation = match (inviter, role) {
        (Some(name), TeamRole::Admin) => tr!("{name} invites you as an admin."),
        (Some(name), _) => tr!("{name} invites you as a member."),
        (None, TeamRole::Admin) => tr!("You are invited as an admin.").to_string(),
        (None, _) => tr!("You are invited as a member.").to_string(),
    };
    let mut parts = vec![invitation];
    if !vaults.is_empty() {
        let vaults = quoted(vaults.iter().map(|vault| vault_name(&vault.name)));
        parts.push(tr!("You can open {vaults}."));
    }
    if keeps_space {
        parts.push(tr!("It takes none of your space.").to_string());
    }
    if let Some(at) = expires_at.and_then(|at| at.parse().ok()) {
        parts.push(tr!("Until {at}.", at = time(at)));
    }
    parts.join(" ")
}

impl JoinPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let teams = Teams::global(cx);
        let name = cx.new(|cx| TextField::new(tr!("Name of the Team"), window, cx));
        let typed = cx.new(|cx| {
            TextField::new(tr!("Invitation Link"), window, cx)
                .placeholder("https://sync.example.com/team-invite/…")
        });
        let mut this = Self {
            _subscriptions: [
                cx.observe_in(&teams, window, |this, _, window, cx| {
                    this.follow(window, cx)
                }),
                cx.subscribe(&name, |this, _, event, cx| match event {
                    TextFieldEvent::Submitted => this.create(cx),
                    _ => cx.notify(),
                }),
                cx.subscribe(&typed, |this, _, event, cx| match event {
                    TextFieldEvent::Submitted => this.use_typed(cx),
                    _ => cx.notify(),
                }),
            ],
            teams,
            opened: None,
            name,
            account: 0,
            typed,
            typed_problem: None,
            problem: None,
            running: None,
        };
        this.follow(window, cx);
        this
    }

    pub fn problem(&self) -> Option<&SharedString> {
        self.problem.as_ref().map(|(_, problem)| problem)
    }

    /// Shows the link that waits. A server where someone is signed in on this computer may be asked
    /// right away, and any other only when the person agrees.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        let teams = self.teams.read(cx);
        let link = teams.link().cloned();
        if link.as_ref() != self.opened.as_ref().map(|opened| &opened.link) {
            self.problem = None;
            self.opened = link.map(|link| Opened {
                link,
                account: None,
                preview: None,
                sign_in: None,
                asking: Task::ready(()),
                _changes: None,
            });
        }
        let Some(opened) = self
            .opened
            .as_ref()
            .filter(|opened| opened.account.is_none())
        else {
            return;
        };
        let known = self.teams.read(cx).offering().into_iter();
        let known = known
            .filter(|account| account.read(cx).signed_in().is_some())
            .find(|account| Some(account.read(cx).server()) == opened.link.asks(cx).as_ref());
        if let Some(account) = known {
            self.look(account, window, cx);
        }
    }

    fn go_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.opened.as_ref();
        if let Some(server) = opened.and_then(|opened| opened.link.asks(cx)) {
            let account = SyncAccount::any_on(&server, cx);
            account.update(cx, SyncAccount::load);
            self.look(account, window, cx);
        }
    }

    /// Asks the server what the link invites to.
    fn look(&mut self, account: Entity<SyncAccount>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = &mut self.opened else {
            return;
        };
        let client = account.read(cx).client().clone();
        let token = opened.link.token.clone();
        let preview = cx.background_spawn(async move { client.preview_team_invite(&token) });
        opened.sign_in =
            Some(cx.new(|cx| BrowserSignInView::of_account(account.clone(), window, cx)));
        opened._changes = Some(cx.observe(&account, |_, _, cx| cx.notify()));
        opened.account = Some(account);
        opened.preview = None;
        opened.asking = cx.spawn(async move |this, cx| {
            let preview = preview.await;
            this.update(cx, |this, cx| {
                if let Some(opened) = &mut this.opened {
                    opened.preview = Some(preview.map_err(|error| invite_problem(&error)));
                }
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    fn use_typed(&mut self, cx: &mut Context<Self>) {
        match self.typed.read(cx).text(cx).parse::<TeamLink>() {
            Ok(link) => {
                self.typed_problem = None;
                self.typed.update(cx, |field, cx| field.set_text("", cx));
                self.set_link(Some(link), cx);
            }
            Err(error) => self.typed_problem = Some(sentence(&error)),
        }
        cx.notify();
    }

    fn set_link(&self, link: Option<TeamLink>, cx: &mut Context<Self>) {
        self.teams.update(cx, |teams, cx| teams.set_link(link, cx));
    }

    /// Asks the server for one thing at a time.
    fn ask<R: Send + 'static>(
        &mut self,
        about: Asked,
        account: &Entity<SyncAccount>,
        ask: impl FnOnce(&Client) -> Result<R> + Send + 'static,
        then: impl FnOnce(&mut Self, R, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.running.is_some() {
            return;
        }
        self.problem = None;
        let client = account.read(cx).client().clone();
        let answer = cx.background_spawn(async move { ask(&client) });
        self.running = Some(cx.spawn(async move |this, cx| {
            let answer = answer.await;
            this.update(cx, |this, cx| {
                this.running = None;
                match answer {
                    Ok(answer) => then(this, answer, cx),
                    Err(error) => {
                        let problem = match about {
                            Asked::Create => problem(&error),
                            _ => invite_problem(&error),
                        };
                        this.problem = Some((about, problem));
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn enter(&self, account: &Entity<SyncAccount>, team: Team, cx: &mut Context<Self>) {
        self.teams
            .update(cx, |teams, cx| teams.enter(account, team, cx));
    }

    pub fn create(&mut self, cx: &mut Context<Self>) {
        let name = self.name.read(cx).text(cx).trim().to_owned();
        let accounts = self.teams.read(cx).offering();
        let account = accounts.get(self.account).or(accounts.first()).cloned();
        let Some(account) = account.filter(|_| !name.is_empty()) else {
            return;
        };
        let owner = account.clone();
        self.ask(
            Asked::Create,
            &account,
            move |client| client.create_team(&name),
            move |this, team, cx| {
                this.name.update(cx, |field, cx| field.set_text("", cx));
                this.enter(&owner, team, cx);
            },
            cx,
        );
    }

    /// Accepts the invitation of the link.
    pub fn accept_link(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = &self.opened else {
            return;
        };
        let Some(account) = opened.account.clone() else {
            return;
        };
        let (token, joining) = (opened.link.token.clone(), account.clone());
        self.ask(
            Asked::Link,
            &account,
            move |client| client.accept_team_invite(TeamInviteKey::Token(&token)),
            move |this, team, cx| {
                this.set_link(None, cx);
                this.enter(&joining, team, cx);
            },
            cx,
        );
    }

    fn accept(&mut self, account: &Entity<SyncAccount>, id: String, cx: &mut Context<Self>) {
        let joining = account.clone();
        self.ask(
            Asked::Invite(id.clone()),
            account,
            move |client| client.accept_team_invite(TeamInviteKey::Id(&id)),
            move |this, team, cx| this.enter(&joining, team, cx),
            cx,
        );
    }

    /// Declines the invitation with an id, or that of the link.
    fn decline(
        &mut self,
        account: &Entity<SyncAccount>,
        id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let answer = confirm(
            tr!("Decline this invitation?"),
            tr!("It ends, and the person who sent it is told."),
            tr!("Decline").as_str(),
            window,
            cx,
        );
        let account = account.clone();
        cx.spawn(async move |this, cx| {
            if !answer.await {
                return;
            }
            this.update(cx, |this, cx| {
                let token = this.opened.as_ref().map(|opened| opened.link.token.clone());
                let about = id.clone().map_or(Asked::Link, Asked::Invite);
                let is_link = id.is_none();
                let asked = account.clone();
                this.ask(
                    about,
                    &account,
                    move |client| match (&id, &token) {
                        (Some(id), _) => client.decline_team_invite(TeamInviteKey::Id(id)),
                        (None, Some(token)) => {
                            client.decline_team_invite(TeamInviteKey::Token(token))
                        }
                        (None, None) => Ok(()),
                    },
                    move |this, (), cx| {
                        if is_link {
                            this.set_link(None, cx);
                        }
                        this.teams.update(cx, |teams, cx| teams.ask(&asked, cx));
                    },
                    cx,
                );
            })
            .ok();
        })
        .detach();
    }

    fn problem_about(&self, about: &Asked) -> Option<SharedString> {
        let problem = self.problem.as_ref().filter(|(known, _)| known == about);
        problem.map(|(_, problem)| problem.clone())
    }

    fn link_part(&self, cx: &Context<Self>) -> Option<Div> {
        let opened = self.opened.as_ref()?;
        let is_running = self.running.is_some();
        let ignore = button(
            "teams.ignore",
            tr!("Ignore"),
            false,
            is_running,
            press(cx, |this, _, cx| this.set_link(None, cx)),
        );
        let row = |title: SharedString| {
            SettingsRow::new("teams.link", title)
                .icon(IconName::Users)
                .problem(self.problem_about(&Asked::Link))
        };
        let section = SettingsSection::new(tr!("Invitation"));
        let part = div().flex().flex_col().gap(rems_from_px(16.));
        let Some(account) = &opened.account else {
            let Some(server) = opened.link.asks(cx) else {
                let text =
                    tr!("The link does not say which server it is from. Ask for another one.");
                let row = row(tr!("This link cannot be used").into()).description(text);
                return Some(part.child(section.child(row.child(ignore))));
            };
            let row = row(tr!("Someone invites you to a team").into()).description(tr!(
                "The link is from {server}. Go on only if you know this server."
            ));
            let go_on = button(
                "teams.go-on",
                tr!("Go On"),
                true,
                false,
                press(cx, Self::go_on),
            );
            return Some(part.child(section.child(row.child(ignore).child(go_on))));
        };
        let preview = match &opened.preview {
            None => {
                let row = row(tr!("Asking the server about the invitation…").into());
                return Some(part.child(section.child(row)));
            }
            Some(Err(problem)) => {
                let row =
                    row(tr!("The invitation cannot be used").into()).problem(Some(problem.clone()));
                return Some(part.child(section.child(row.child(ignore))));
            }
            Some(Ok(preview)) => preview,
        };
        let is_signed_in = account.read(cx).signed_in().is_some();
        let keeps_space = is_signed_in && self.teams.read(cx).has_plans(account);
        let text = about(
            preview.inviter_name.as_deref(),
            preview.role,
            &preview.vaults,
            preview.expires_at.as_deref(),
            keeps_space,
        );
        let official = &cx.global::<SyncServices>().official;
        let server = account.read(cx).server();
        let text = match official.as_ref() == Some(server) {
            true => text,
            false => tr!("{text} On {server}."),
        };
        let row = row(preview.team_name.clone().into()).description(text);
        if !is_signed_in {
            let section = section
                .child(row.child(ignore))
                .footer(tr!("Sign in below to answer."));
            return Some(part.child(section).children(opened.sign_in.clone()));
        }
        let declining = account.clone();
        let decline = button(
            "teams.decline",
            tr!("Decline…"),
            false,
            is_running,
            press(cx, move |this, window, cx| {
                this.decline(&declining, None, window, cx);
            }),
        );
        let join = button(
            "teams.join",
            tr!("Join Team"),
            true,
            is_running,
            press(cx, |this, _, cx| this.accept_link(cx)),
        );
        let this = cx.weak_entity();
        let choose = move |account: &Entity<SyncAccount>, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.look(account.clone(), window, cx))
                .ok();
        };
        let accounts = signed_in_beside(account, cx);
        let id = "teams.link-account";
        let choice = account_choice(id, tr!("Join As"), accounts, account, choose, cx);
        let choice = choice.map(|choice| SettingsRow::new(id, tr!("Join As")).child(choice));
        let section = section
            .child(row.child(ignore).child(decline).child(join))
            .children(choice);
        Some(part.child(section))
    }

    fn invite_row(
        &self,
        account: &Entity<SyncAccount>,
        invite: &TeamInvite,
        cx: &Context<Self>,
    ) -> SettingsRow {
        let is_running = self.running.is_some();
        let text = about(
            invite.inviter_name.as_deref(),
            invite.role,
            &invite.vaults,
            invite.expires_at.as_deref(),
            self.teams.read(cx).has_plans(account),
        );
        let (declining, declined) = (account.clone(), invite.id.clone());
        let (accepting, accepted) = (account.clone(), invite.id.clone());
        SettingsRow::new(
            format!("teams.invite-{}", invite.id),
            invite.team_name.clone(),
        )
        .icon(IconName::Mail)
        .description(text)
        .problem(self.problem_about(&Asked::Invite(invite.id.clone())))
        .child(button(
            format!("teams.decline-{}", invite.team_name),
            tr!("Decline…"),
            false,
            is_running,
            press(cx, move |this, window, cx| {
                this.decline(&declining, Some(declined.clone()), window, cx);
            }),
        ))
        .child(button(
            format!("teams.accept-{}", invite.team_name),
            tr!("Join Team"),
            true,
            is_running,
            press(cx, move |this, _, cx| {
                this.accept(&accepting, accepted.clone(), cx);
            }),
        ))
    }

    fn new_team(&self, cx: &Context<Self>) -> Option<SettingsSection> {
        let accounts = self.teams.read(cx).offering();
        if accounts.is_empty() {
            return None;
        }
        let choice = (accounts.len() > 1).then(|| {
            let names = accounts.iter().map(|account| {
                let account = account.read(cx);
                let email = account.signed_in().map(|own| own.email.clone());
                tr!(
                    "{email} on {server}",
                    email = email.unwrap_or_default(),
                    server = account.server()
                )
            });
            let this = cx.weak_entity();
            let selected = self.account.min(accounts.len() - 1);
            let choice = PopUpButton::new("teams.account", tr!("Account"), names, selected);
            let choice = choice.on_select(move |account, _, cx| {
                this.update(cx, |this, cx| {
                    this.account = account;
                    cx.notify();
                })
                .ok();
            });
            SettingsRow::new("teams.account-row", tr!("Account")).child(choice)
        });
        let is_ready = !self.name.read(cx).text(cx).trim().is_empty() && self.running.is_none();
        let create = button(
            "teams.create",
            tr!("Create Team"),
            true,
            !is_ready,
            press(cx, |this, _, cx| this.create(cx)),
        );
        let problem = self.problem_about(&Asked::Create);
        Some(
            SettingsSection::new(tr!("New Team"))
                .children(choice)
                .child(field("teams.name", tr!("Name"), self.name.clone()).child(create))
                .children(problem.map(|problem| buttons("teams.problem", Some(&problem), [])))
                .footer(tr!(
                    "One place for several vaults with the same people. You decide who opens \
                     each of them."
                )),
        )
    }

    fn typed_link(&self, cx: &Context<Self>) -> SettingsSection {
        let is_empty = self.typed.read(cx).text(cx).trim().is_empty();
        let open = button(
            "teams.open-link",
            tr!("Open"),
            false,
            is_empty,
            press(cx, |this, _, cx| this.use_typed(cx)),
        );
        SettingsSection::new(tr!("Join a Team")).child(
            field("teams.typed", tr!("Invitation Link"), self.typed.clone())
                .problem(self.typed_problem.clone())
                .child(open),
        )
    }
}

impl Render for JoinPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let teams = self.teams.read(cx);
        let invites = teams.invites();
        let invites: Vec<_> = invites
            .map(|(account, invite)| self.invite_row(account, invite, cx))
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(22.))
            .children(self.link_part(cx))
            .children(
                (!invites.is_empty())
                    .then(|| SettingsSection::new(tr!("Invitations")).children(invites)),
            )
            .children(self.new_team(cx))
            .child(self.typed_link(cx))
    }
}
