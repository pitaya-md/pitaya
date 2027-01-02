use language::tr;
use std::str::FromStr;

use gpui::App;
use secrets::Secret;
use settings_ui::open_settings;
use sync_client::ServerUrl;
use sync_ui::SyncServices;
use thiserror::Error;
use workspace::{AppLink, AppLinkKind, AppLinkKinds, IdTaken};

use crate::{Teams, teams::JOIN_PAGE};

const KIND: &str = "team-invite";

/// A link that lets whoever has it join a team.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TeamLink {
    pub token: Secret,
    /// Nothing when the link does not name it.
    pub server: Option<ServerUrl>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("this is not a link to join a team"))]
pub struct NotATeamLink;

impl TeamLink {
    /// Reads `pitaya://team-invite/{token}?server={address}`.
    fn of(link: &AppLink) -> Option<Self> {
        if link.kind() != KIND {
            return None;
        }
        let server = link.parameter("server").map(|server| server.parse());
        Some(Self {
            token: token(link.path())?,
            server: server.transpose().ok()?,
        })
    }

    /// The server to ask about it, once the person agrees.
    pub(crate) fn asks(&self, cx: &App) -> Option<ServerUrl> {
        let official = &cx.global::<SyncServices>().official;
        self.server.as_ref().or(official.as_ref()).cloned()
    }
}

fn token(text: &str) -> Option<Secret> {
    let is_token = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    let is_one = !text.is_empty() && text.bytes().all(is_token);
    is_one.then(|| Secret::new(text.to_owned()))
}

impl FromStr for TeamLink {
    type Err = NotATeamLink;

    /// Reads a link of the app or the address of the page of the server.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        if AppLink::is_one(text) {
            let link = AppLink::parse(text).ok_or(NotATeamLink)?;
            return Self::of(&link).ok_or(NotATeamLink);
        }
        let (server, rest) = text.split_once("/team-invite/").ok_or(NotATeamLink)?;
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        Ok(Self {
            token: token(&rest[..end]).ok_or(NotATeamLink)?,
            server: Some(server.parse().map_err(|_| NotATeamLink)?),
        })
    }
}

pub(crate) fn register(cx: &mut App) -> Result<(), IdTaken> {
    AppLinkKinds::add(AppLinkKind::new(KIND, show), cx)
}

/// Shows the invitation. Only the person accepts it.
fn show(link: &AppLink, cx: &mut App) -> bool {
    let Some(link) = TeamLink::of(link) else {
        return false;
    };
    Teams::global(cx).update(cx, |teams, cx| teams.set_link(Some(link), cx));
    open_settings(Some(JOIN_PAGE), cx);
    true
}
