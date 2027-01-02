//! Sync in the app: the account, which vault on the server a folder belongs to, the state in the
//! status bar, conflicts and the log. It draws what `sync_engine` does and holds no rules of its
//! own.
//!
//! Sync is off until a person turns it on. Before that, nothing asks a server or the keychain.

mod account;
mod account_choice;
mod account_lists;
mod account_news;
mod account_page;
mod account_vaults;
mod activity_row;
mod both_versions;
mod browser;
mod choice_row;
mod conflict_view;
pub mod dialog;
mod exclude_dialog;
mod excluded;
mod existing_vaults;
pub mod form;
mod invitations;
mod links;
mod log_view;
mod new_vault;
mod page;
mod permission;
mod protection_dialog;
mod sent_invites;
mod server_versions;
mod services;
mod setup;
mod space;
mod start;
mod status_item;
mod trades;
mod tree_row;
mod unlock;
mod vault_choice;
mod vault_sync;

use std::fmt::Display;

use gpui::{App, SharedString};
use history_ui::RemoteHistory;
use language::tr;
use settings_ui::open_settings;
use sync::{TeamId, wire::Member};
use ui::IconName;
use workspace::{Command, Commands, IdTaken};

pub use account::{AccountState, SyncAccount};
pub use account_choice::{account_choice, signed_in_beside};
pub use account_lists::{AccountLists, VaultPlace};
pub use account_news::AccountNews;
pub use account_page::{AccountPage, read_photo};
pub use account_vaults::{AccountVaults, LOST, WAITING};
pub use browser::BrowserSignInView;
pub use choice_row::ChoiceRow;
pub use conflict_view::ConflictView;
pub use log_view::LogView;
pub use new_vault::new_vault_in;
pub use page::{SyncPage, SyncPart};
pub use sent_invites::{InviteOutcome, SentInvite, SentInvites, emails, emails_field};
pub use services::SyncServices;
pub use status_item::SyncStatus;
pub use sync_engine::{UnknownAccess, follow_known_access};
pub use tree_row::TreeRow;
pub use vault_sync::{ReachAsked, RemoteChoice, Summary, TextSetAside, VaultSync, sharing_problem};

language::translations!();

/// Adds sync to every vault that opens. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    if !cx.has_global::<SyncServices>() {
        cx.set_global(SyncServices::of_the_system());
    }
    vault_sync::init(cx);
    permission::init(cx);
    row_list::init(cx);
    cx.set_global(RemoteHistory(server_versions::of));
    start::register(cx);
    account_page::register(cx);
    page::register(cx);
    account_vaults::register(cx);
    links::register(cx)?;
    excluded::register(cx)?;
    status_item::register(cx)?;
    let commands = [
        Command::in_workspace("sync.now", tr!("Sync Now"), |workspace, _, cx| {
            VaultSync::of(workspace.vault(), cx).update(cx, VaultSync::sync_now);
        })
        .icon(IconName::Reload),
        Command::in_workspace(
            "sync.pause",
            tr!("Pause or Resume Sync"),
            |workspace, _, cx| {
                VaultSync::of(workspace.vault(), cx).update(cx, VaultSync::toggle_paused);
            },
        ),
        Command::in_workspace(
            "sync.conflicts",
            tr!("Resolve Sync Conflicts…"),
            |workspace, window, cx| ConflictView::open(None, workspace, window, cx),
        ),
        Command::in_workspace("sync.log", tr!("Sync Log…"), LogView::open),
        Command::in_workspace("sync.settings", tr!("Open Sync Settings"), |_, _, cx| {
            open_settings(Some(page::PAGE), cx);
        }),
    ];
    Commands::register(tr!("Sync"), commands, cx)
}

/// The page of a team in the settings.
pub fn team_page_id(team: &TeamId) -> String {
    format!("team.{team}")
}

/// What people call a member.
pub fn member_name(member: &Member) -> &str {
    match member.display_name.trim() {
        "" => &member.email,
        name => name,
    }
}

/// Errors are written as parts of a sentence.
pub fn sentence(error: &impl Display) -> SharedString {
    let text = error.to_string();
    let mut letters = text.chars();
    let start = letters.next().into_iter().flat_map(char::to_uppercase);
    start.chain(letters).collect::<String>().into()
}
