//! Teams in the settings: a page for each team with its vaults, its people and its settings, and a
//! page to make or join one. The server knows who is in a team, so nothing here is on disk.

mod access;
mod invite_dialog;
mod join_page;
mod leaving;
mod link;
mod open_team;
mod person_dialog;
mod team_page;
mod teams;
mod vault_dialog;

use gpui::{App, SharedString};
use language::{Text, tr};
use sync::wire::{TeamInvite, TeamMember, TeamRole};
use sync_client::Error;
use sync_ui::sentence;
use workspace::IdTaken;

language::translations!();

pub use invite_dialog::InviteDialog;
pub use join_page::JoinPage;
pub use link::{NotATeamLink, TeamLink};
pub use open_team::{Details, OpenTeam};
pub use person_dialog::PersonDialog;
pub use team_page::TeamPage;
pub use teams::Teams;
pub use vault_dialog::VaultDialog;

/// Call it after `sync_ui::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    teams::init(cx);
    link::register(cx)
}

fn name_of(member: &TeamMember) -> SharedString {
    named(&member.display_name, &member.email)
}

fn named(name: &str, email: &str) -> SharedString {
    match name.trim() {
        "" => email.to_owned().into(),
        name => name.to_owned().into(),
    }
}

fn vault_name(name: &str) -> SharedString {
    named(name, tr!("Untitled Vault").as_str())
}

fn team_role_name(role: TeamRole) -> Text {
    match role {
        TeamRole::Owner => tr!("Owner"),
        TeamRole::Admin => tr!("Admin"),
        TeamRole::Member | TeamRole::Unknown => tr!("Member"),
    }
}

/// The names in quotation marks, as a part of a sentence.
fn quoted(names: impl IntoIterator<Item = SharedString>) -> String {
    let names: Vec<_> = names.into_iter().map(|name| format!("“{name}”")).collect();
    match names.as_slice() {
        [] => String::new(),
        [name] => name.clone(),
        [start @ .., last] => tr!("{names} and {last}", names = start.join(", ")),
    }
}

/// The vaults that an invitation opens, as a part of a sentence.
fn invited_vaults(invite: &TeamInvite) -> String {
    quoted(invite.vaults.iter().map(|vault| vault_name(&vault.name)))
}

fn code(error: &Error) -> Option<&str> {
    match error {
        Error::NoAccess(refused) | Error::Rejected(refused) => refused.code.as_deref(),
        _ => None,
    }
}

/// What a person reads when the server refuses something about a team.
fn problem(error: &Error) -> SharedString {
    match code(error) {
        Some("insufficient_role") => tr!("Only the owner of the team can do this").into(),
        Some("vault_access_denied") => tr!("You are not in this team any more").into(),
        Some("domain_not_allowed") => tr!("The vault takes only certain email domains").into(),
        Some("already_exists") => {
            tr!("This person is in the team or has an invitation already").into()
        }
        Some("limit_reached") => tr!("There are as many as the server allows").into(),
        Some("feature_disabled") => tr!("The server does not offer this").into(),
        _ => sentence(error),
    }
}
