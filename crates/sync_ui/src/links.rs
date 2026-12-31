use std::str::FromStr;

use gpui::{App, Global};
use onboarding::Door;
use settings::Page;
use settings_ui::open_settings;
use sync_client::{InvalidInviteLink, InviteLink, InviteSecrets, ServerUrl};
use workspace::{AppLink, AppLinkKind, AppLinkKinds, IdTaken};

use crate::{SyncServices, VaultSync, browser, page::PAGE};

/// The invitation of a link that opened the app or that the person pasted. It waits here until the
/// person accepts, declines or ignores it.
#[derive(Default)]
pub(crate) struct WaitingInvite(Option<Invite>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Invite {
    pub secrets: InviteSecrets,
    /// Nothing when the link does not name it.
    pub server: Option<ServerUrl>,
}

impl Global for WaitingInvite {}

impl WaitingInvite {
    pub fn get(cx: &App) -> Option<Invite> {
        cx.try_global::<Self>()?.0.clone()
    }

    pub fn set(invite: Option<Invite>, cx: &mut App) {
        cx.set_global(Self(invite));
    }
}

impl Invite {
    /// Reads `pitaya://invite/{token}?server={address}#k={key}`.
    pub fn of(link: &AppLink) -> Option<Self> {
        if link.kind() != "invite" {
            return None;
        }
        let server = link.parameter("server").map(|server| server.parse());
        Some(Self {
            secrets: InviteSecrets::parse(link.path(), link.fragment()).ok()?,
            server: server.transpose().ok()?,
        })
    }

    /// The server to ask about it, once the person agrees.
    pub fn asks(&self, cx: &App) -> Option<ServerUrl> {
        let official = &cx.global::<SyncServices>().official;
        self.server.as_ref().or(official.as_ref()).cloned()
    }
}

impl FromStr for Invite {
    type Err = InvalidInviteLink;

    /// Reads a link of the app or the address of the page of the server.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if AppLink::is_one(text) {
            let link = AppLink::parse(text.trim());
            let invite = link.and_then(|link| Self::of(&link));
            return invite.ok_or(InvalidInviteLink::NotAnInvitation);
        }
        Ok(text.parse::<InviteLink>()?.into())
    }
}

impl From<InviteLink> for Invite {
    fn from(link: InviteLink) -> Self {
        Self {
            secrets: link.secrets,
            server: Some(link.server),
        }
    }
}

pub(crate) fn register(cx: &mut App) -> Result<(), IdTaken> {
    AppLinkKinds::add(AppLinkKind::new("invite", show_invite), cx)?;
    AppLinkKinds::add(AppLinkKind::new("sign-in", browser::take_link), cx)?;
    AppLinkKinds::add(AppLinkKind::new("sync", finish_checkout), cx)?;
    AppLinkKinds::add(AppLinkKind::new("billing", |_, _| true), cx)
}

/// Shows the invitation. Only the person accepts it.
fn show_invite(link: &AppLink, cx: &mut App) -> bool {
    let Some(invite) = Invite::of(link) else {
        return false;
    };
    WaitingInvite::set(Some(invite), cx);
    if !onboarding::enter(Door::Invitation, cx) {
        open_settings(Some(Page::Vaults.id()), cx);
    }
    true
}

/// Comes after a purchase. It proves nothing, so the server is asked again.
fn finish_checkout(link: &AppLink, cx: &mut App) -> bool {
    if link.path() != "checkout-complete" {
        return false;
    }
    VaultSync::all_look_at_plan_again(cx);
    open_settings(Some(PAGE), cx);
    true
}
