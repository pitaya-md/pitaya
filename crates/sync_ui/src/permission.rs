//! What this person may change in a linked vault, as the server said last. The vault refuses the
//! rest, so nothing is written that sync would have to undo.

use std::path::Path;

use gpui::{App, Context, EventEmitter};
use serde::{Deserialize, Serialize};
use sync::{Access, AccessLevel, AccessRule, VaultId};
use ui::{Toast, ToastKind};
use vault::VaultPath;
use workspace::{AppStore, Commands, Workspace, note_title};

use crate::{VaultSync, trades};

pub(crate) use sync_engine::{Permission, can_write};

/// The limits of this person in the vault, for the time without the server. The app keeps them, and
/// not the vault, because the folder can be on another computer with another account too.
#[derive(Serialize, Deserialize)]
struct KnownLimits {
    vault: VaultId,
    base: AccessLevel,
    rules: Vec<AccessRule>,
}

/// What this person could change when the app last heard from the server.
pub(crate) fn known_access(root: &Path, vault: &VaultId, cx: &App) -> Option<Access> {
    sync_engine::access_from(AppStore::access(root, cx)?, vault)
}

pub(crate) fn keep_access(root: &Path, vault: &VaultId, access: &Access, cx: &mut App) {
    let limits = match access {
        Access::Full => None,
        Access::Limited { base, rules } => Some(KnownLimits {
            vault: vault.clone(),
            base: *base,
            rules: rules.clone(),
        }),
    };
    let limits = limits.map(serde_json::to_value).transpose();
    match limits {
        Ok(limits) => AppStore::set_access(root, limits, cx),
        Err(error) => log::error!("the access to a vault cannot be kept: {error}"),
    }
}

/// Sync took changes of this person back and kept their text.
pub(crate) struct Undone(pub Vec<VaultPath>);

impl EventEmitter<Undone> for VaultSync {}

/// This many files went to the trash, because this person can no longer open them.
pub(crate) struct Lost(pub usize);

impl EventEmitter<Lost> for VaultSync {}

pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<Workspace>(|workspace, _, cx| {
        let sync = VaultSync::of(workspace.vault(), cx);
        cx.subscribe(&sync, |workspace, _, Undone(files), cx| {
            show_undone(files, workspace, cx);
        })
        .detach();
        cx.subscribe(&sync, |workspace, _, Lost(count), cx| {
            show_lost(*count, workspace, cx);
        })
        .detach();
        trades::follow(&sync, cx);
    })
    .detach();
}

/// Stays until the person dismisses it, because it can come while they are away.
fn show_undone(files: &[VaultPath], workspace: &Workspace, cx: &mut Context<Workspace>) {
    let text = match files {
        [file] => format!("Your changes to “{}” were undone", note_title(file)),
        files => format!("Your changes to {} files were undone", files.len()),
    };
    let toast = Toast::new(ToastKind::Error, text)
        .description("You can only view what is there. A copy of what you wrote is kept.");
    let toast = with_command(toast, "Show Copy", "vault.show-recovered", cx);
    workspace.show_toast(toast, cx);
}

fn show_lost(count: usize, workspace: &Workspace, cx: &mut Context<Workspace>) {
    let text = match count {
        1 => "You no longer have access to a file".to_owned(),
        count => format!("You no longer have access to {count} files"),
    };
    let place = match count {
        1 => "It is",
        _ => "They are",
    };
    let toast = Toast::new(ToastKind::Error, text).description(format!(
        "{place} now under Deleted Notes, on this computer only, with the changes you had not \
         sent. Text you were typing is under File > Show Recovered Texts."
    ));
    let toast = with_command(toast, "Show Deleted Notes", "sync.open-deleted", cx);
    workspace.show_toast(toast, cx);
}

fn with_command(toast: Toast, label: &'static str, command: &str, cx: &App) -> Toast {
    match Commands::get(command, cx) {
        Some(command) => {
            let action = command.action().boxed_clone();
            toast.action(label, move |window, cx| {
                window.dispatch_action(action.boxed_clone(), cx);
            })
        }
        None => toast,
    }
}
