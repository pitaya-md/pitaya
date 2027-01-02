use gpui::{AppContext, Context, Div, ParentElement, SharedString, Styled, Window, div};
use language::{Text, tr};
use onboarding::motion::Screen;
use onboarding::pieces::{field, form, link, links, main_button, named, note, picture, screen};
use sync::{
    Role,
    wire::{InvitePreview, RemoteVault, VaultInvite},
};
use sync_client::{Client, Error, InviteSecrets, Joined, Result};
use ui::IconName;

use super::{
    AccountStart, AfterKeys, Stage, Way,
    screens::{card, press},
    server_problem, way_with,
};
use crate::{
    SyncAccount, SyncServices,
    account_vaults::{folders_here, name_of},
    invitations::{invite_problem, vault_name},
    links::Invite,
    sentence,
};

/// A vault that someone invites to, until the person says yes or no.
pub(super) struct Invited {
    answer: Answer,
    vault: SharedString,
    inviter: Option<String>,
    role: Role,
    member_count: Option<u32>,
}

#[derive(Clone)]
enum Answer {
    Link(InviteSecrets),
    /// The id of an invitation that the account got.
    Received(String),
}

/// Why an invitation leads nowhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Refusal {
    Expired,
    Used,
    ForAnother,
    Gone,
}

enum Outcome {
    Joined(Box<RemoteVault>, Result<Way>),
    /// The person is a member, so the invitation still waits.
    MemberAlready,
}

impl Refusal {
    /// Nothing when the invitation may still be good.
    fn of(error: &Error) -> Option<Self> {
        let code = match error {
            Error::NotFound => return Some(Self::Gone),
            Error::InviteForAnother => return Some(Self::ForAnother),
            Error::NoAccess(refused) | Error::Rejected(refused) => refused.code.as_deref(),
            _ => None,
        };
        match code? {
            "invite_expired" => Some(Self::Expired),
            "already_exists" => Some(Self::Used),
            "vault_access_denied" => Some(Self::ForAnother),
            _ => None,
        }
    }
}

impl Invited {
    fn by_link(secrets: InviteSecrets, preview: InvitePreview) -> Self {
        Self {
            answer: Answer::Link(secrets),
            vault: vault_name(&preview.vault_name),
            inviter: preview.inviter_name,
            role: preview.role,
            member_count: preview.member_count,
        }
    }

    fn received(invite: VaultInvite) -> Self {
        Self {
            answer: Answer::Received(invite.id),
            vault: vault_name(&invite.vault_name),
            inviter: invite.inviter_name,
            role: invite.role,
            member_count: None,
        }
    }
}

pub(super) fn who_invites(inviter: Option<&str>) -> String {
    let inviter = inviter.map(str::trim).filter(|name| !name.is_empty());
    match inviter {
        Some(inviter) => tr!("{inviter} invited you"),
        None => tr!("Someone invited you").to_string(),
    }
}

pub(super) fn may(role: Role) -> Text {
    match role {
        Role::Owner | Role::Admin => tr!("You can read and edit the notes, and manage the vault"),
        Role::Editor => tr!("You can read and edit the notes"),
        Role::Viewer | Role::Unknown => tr!("You can read the notes"),
        Role::Guest => tr!("You can see only what is shared with you"),
    }
}

impl Answer {
    fn is_still_open(&self, client: &Client) -> bool {
        match self {
            Self::Link(secrets) => client.preview_invite(&secrets.token).is_ok(),
            Self::Received(id) => {
                let invites = client.invites().unwrap_or_default();
                let mut waiting = invites.iter().filter(|invite| !invite.accepted);
                waiting.any(|invite| invite.id == *id)
            }
        }
    }

    /// Joins the vault. Blocks.
    fn accept(&self, client: &Client) -> Result<Outcome> {
        let joined = match self {
            Self::Link(secrets) => client.accept_invite_link(secrets),
            Self::Received(id) => client
                .accept_invite(id)
                .map(|vault| Joined { vault, key: None }),
        };
        let vault = match joined {
            Ok(joined) => joined.vault,
            Err(error)
                if Refusal::of(&error) == Some(Refusal::Used) && self.is_still_open(client) =>
            {
                return Ok(Outcome::MemberAlready);
            }
            Err(error) => return Err(error),
        };
        // The invitation is used up, so the person is in, whatever comes now.
        let way = client.vault_key(&vault.id).map(|key| way_with(&key));
        Ok(Outcome::Joined(Box::new(vault), way))
    }
}

impl AccountStart {
    /// What the link says that opened the app, or else what the person pasted.
    fn invite(&self, cx: &gpui::App) -> Option<Invite> {
        let typed = || self.invite_link.read(cx).text(cx).parse().ok();
        self.opened_invite.clone().or_else(typed)
    }

    pub(super) fn look_at_invite(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(invite) = self.invite(cx) else {
            let written = self.invite_link.read(cx).text(cx);
            let problem = written.parse::<Invite>().err();
            self.problem = problem.map(|error| sentence(&error));
            return cx.notify();
        };
        let Some(server) = invite.asks(cx) else {
            return;
        };
        let account = SyncAccount::any_on(&server, cx);
        let client = account.read(cx).client().clone();
        let token = invite.secrets.token.clone();
        let done = move |this: &mut Self, preview, window: &mut Window, cx: &mut Context<Self>| {
            match preview {
                Ok(preview) => {
                    this.invited = Some(Invited::by_link(invite.secrets, preview));
                    this.use_account(account, window, cx);
                }
                Err(error) => match Refusal::of(&error) {
                    Some(refusal) => this.show(Stage::Refused(refusal), window, cx),
                    None => this.problem = Some(server_problem(&server, &error)),
                },
            }
        };
        self.work(move || client.preview_invite(&token), done, window, cx);
    }

    pub(super) fn consider(
        &mut self,
        invite: VaultInvite,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invited = Some(Invited::received(invite));
        self.show(Stage::Invited, window, cx);
    }

    pub(super) fn not_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_invite(cx);
        self.show_vaults(window, cx);
    }

    pub(super) fn forget_invite(&mut self, cx: &mut Context<Self>) {
        self.invited = None;
        self.opened_invite = None;
        self.invite_link
            .update(cx, |link, cx| link.set_text("", cx));
    }

    fn paste_another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_invite(cx);
        self.show(Stage::Invitation, window, cx);
    }

    pub(super) fn accept(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(invited), Some(account)) = (&self.invited, &self.account) else {
            return;
        };
        let (client, answer) = (account.read(cx).client().clone(), invited.answer.clone());
        let is_private = matches!(&answer, Answer::Link(secrets) if secrets.key.is_some());
        if is_private && !self.has_keys(cx) {
            return self.with_keys(AfterKeys::Accept, window, cx);
        }
        let here = folders_here(cx);
        let work = cx.background_spawn(async move { (answer.accept(&client), here.await) });
        let done =
            |this: &mut Self, (outcome, here), window: &mut Window, cx: &mut Context<Self>| {
                this.here = here;
                match outcome {
                    Ok(Outcome::Joined(vault, way)) => {
                        this.forget_invite(cx);
                        match this.folder_of(&vault, cx).cloned() {
                            Some(folder) => this.open(folder, window, cx),
                            None => match way {
                                Ok(way) => this.go(way, *vault, window, cx),
                                Err(Error::KeysLocked) => {
                                    this.with_keys(AfterKeys::Open(*vault), window, cx);
                                }
                                Err(error) => {
                                    this.show(Stage::Joined(*vault), window, cx);
                                    this.fail(&error, cx);
                                }
                            },
                        }
                    }
                    Ok(Outcome::MemberAlready) => {
                        this.not_now(window, cx);
                        let problem =
                            tr!("You are in this vault already. The invitation was not used.");
                        this.problem = Some(problem.into());
                    }
                    Err(error) => match Refusal::of(&error) {
                        Some(refusal) => this.show(Stage::Refused(refusal), window, cx),
                        None if matches!(error, Error::SignedOut) => {
                            this.fail(&error, cx);
                        }
                        None => this.problem = Some(sentence(&invite_problem(&error))),
                    },
                }
            };
        self.wait_for(work, done, window, cx);
    }

    /// The server that a link leads to, before it is asked anything.
    fn server_of(&self, invite: &Invite, cx: &gpui::App) -> Div {
        let official = cx.global::<SyncServices>().official.as_ref();
        let asks = invite.asks(cx);
        let is_official = asks.is_some() && asks.as_ref() == official;
        let text = match (&invite.server, &asks) {
            (_, None) => {
                return note(tr!(
                    "The link does not say which server it is from. Paste the whole address of \
                     the invitation instead."
                ));
            }
            (Some(_), _) if is_official => tr!("The server of Pitaya"),
            (Some(_), _) => tr!("Go on only if you know this server"),
            (None, _) => tr!("The link names no server, so Pitaya asks this one"),
        };
        let server = asks.map(|server| SharedString::from(server.to_string()));
        card(
            IconName::Server,
            server.unwrap_or_default(),
            text,
            div(),
            cx,
        )
    }

    pub(super) fn invitation(&self, cx: &Context<Self>) -> Screen {
        let invite = self.invite(cx);
        let words = match self.opened_invite {
            Some(_) => screen(
                tr!("You opened an invitation"),
                tr!("Pitaya asks this server about it when you continue."),
            ),
            None => screen(
                tr!("Paste your invitation"),
                tr!("It is the link that someone sent you."),
            ),
        };
        let can_ask = invite
            .as_ref()
            .is_some_and(|invite| invite.asks(cx).is_some());
        let has_text = !self.invite_link.read(cx).text(cx).trim().is_empty();
        let label = if self.is_busy {
            tr!("Looking")
        } else {
            tr!("Continue")
        };
        let is_ready = !self.is_busy && (can_ask || invite.is_none() && has_text);
        let mut screen = self.ask(words, Some(picture(IconName::Mail, true, cx)), cx);
        if self.opened_invite.is_none() {
            let link = named("start.invite-link").child(self.invite_link.clone());
            screen = screen.child(form().child(field(tr!("Invitation link")).child(link)));
        }
        let server = invite.map(|invite| self.server_of(&invite, cx));
        screen
            .children(server.map(|server| server.mt(ui::rems_from_px(12.))))
            .child(main_button(
                "start.go",
                label,
                is_ready,
                press(cx, Self::look_at_invite),
            ))
    }

    pub(super) fn invited_screen(&self, cx: &Context<Self>) -> Screen {
        let Some(invited) = &self.invited else {
            return Screen::default();
        };
        let account = self.account.as_ref().map(|account| account.read(cx));
        let email = account.and_then(SyncAccount::signed_in);
        let email = email.map(|account| account.email.clone());
        let place = match self.own_server(cx) {
            Some(_) => tr!("Your account on this server"),
            None => tr!("Your Pitaya account"),
        };
        let people = invited.member_count.map(|count| {
            note(tr!(
                count,
                one: "{count} person is in this vault now.",
                other: "{count} people are in this vault now.",
            ))
        });
        let label = if self.is_busy {
            tr!("Joining")
        } else {
            tr!("Accept Invitation")
        };
        let is_ready = !self.is_busy;
        let screen = self.ask(
            screen(
                tr!("Join {vault}?", vault = invited.vault),
                format!(
                    "{}. {}. {}",
                    who_invites(invited.inviter.as_deref()),
                    may(invited.role),
                    tr!("The other members see your name.")
                ),
            ),
            Some(picture(IconName::Users, true, cx)),
            cx,
        );
        screen
            .child(card(
                IconName::User,
                email.unwrap_or_default().into(),
                place,
                div(),
                cx,
            ))
            .children(people)
            .child(main_button(
                "start.go",
                label,
                is_ready,
                press(cx, Self::accept),
            ))
            .child(links().child(link(
                "start.not-now",
                tr!("Not Now"),
                press(cx, |this, window, cx| {
                    if !this.is_busy {
                        this.not_now(window, cx);
                    }
                }),
            )))
    }

    fn ask_again(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Stage::Joined(vault) = &self.stage {
            self.ask_way(vault.clone(), window, cx);
        }
    }

    pub(super) fn joined(&self, vault: &RemoteVault, cx: &Context<Self>) -> Screen {
        self.ask(
            screen(
                tr!("You are in {vault} now", vault = name_of(vault)),
                tr!(
                    "Pitaya could not find out yet whether it opens for you. The vault stays in \
                     your list, also if you ask later."
                ),
            ),
            Some(picture(IconName::Users, true, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            if self.is_busy {
                tr!("Asking")
            } else {
                tr!("Try Again")
            },
            !self.is_busy,
            press(cx, Self::ask_again),
        ))
        .child(links().child(link(
            "start.my-vaults",
            tr!("Open my vaults"),
            press(cx, Self::show_vaults),
        )))
    }

    pub(super) fn refused(&self, refusal: Refusal, cx: &Context<Self>) -> Screen {
        const ASK: Text =
            tr!("Ask the person who sent it for another one. Nothing changed in your account.");
        let (title, text) = match refusal {
            Refusal::Expired => (tr!("This invitation has expired"), ASK),
            Refusal::Used => (tr!("This invitation was used already"), ASK),
            Refusal::Gone => (tr!("This invitation does not exist any more"), ASK),
            Refusal::ForAnother => (
                tr!("This invitation is for another account"),
                tr!(
                    "Sign in with the email that got the invitation, or ask the person who sent \
                     it for another one."
                ),
            ),
        };
        let account = self.account.as_ref().map(|account| account.read(cx));
        let is_signed_in = account.is_some_and(|account| account.signed_in().is_some());
        let out = match is_signed_in {
            true => link(
                "start.my-vaults",
                tr!("Open my vaults"),
                press(cx, Self::not_now),
            ),
            false => link(
                "start.leave",
                tr!("Back to the start"),
                press(cx, Self::leave),
            ),
        };
        self.ask(
            screen(title, text),
            Some(picture(IconName::Mail, false, cx)),
            cx,
        )
        .child(main_button(
            "start.go",
            tr!("Paste Another Invitation"),
            true,
            press(cx, Self::paste_another),
        ))
        .child(links().child(out))
    }
}
