//! What this person may change in a linked vault, as the server said last. The vault refuses the
//! rest, so nothing is written that sync would have to undo.

use std::path::Path;

use gpui::{App, Context, EventEmitter};
use language::{Text, tr};
use sync::{Access, VaultId};
use ui::{Toast, ToastKind};
use vault::VaultPath;
use workspace::{AppStore, Commands, Workspace, note_title};

use crate::{VaultSync, trades};

pub(crate) use sync_engine::{Permission, can_write};

/// What this person could change when the app last heard from the server.
pub(crate) fn known_access(root: &Path, vault: &VaultId, cx: &App) -> Option<Access> {
    sync_engine::access_from(AppStore::access(root, cx)?, vault)
}

pub(crate) fn keep_access(root: &Path, vault: &VaultId, access: &Access, cx: &mut App) {
    AppStore::set_access(root, sync_engine::limits_of(access, vault), cx);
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
        [file] => tr!(
            "Your changes to “{file}” were undone",
            file = note_title(file)
        ),
        files => tr!(
            "Your changes to {files} files were undone",
            files = files.len()
        ),
    };
    let toast = Toast::new(ToastKind::Error, text).description(tr!(
        "You can only view what is there. A copy of what you wrote is kept."
    ));
    let toast = with_command(toast, tr!("Show Copy"), "vault.show-recovered", cx);
    workspace.show_toast(toast, cx);
}

fn show_lost(count: usize, workspace: &Workspace, cx: &mut Context<Workspace>) {
    let text = match count {
        1 => tr!("You no longer have access to a file").to_string(),
        count => tr!("You no longer have access to {count} files"),
    };
    let place = match count {
        1 => {
            tr!(
                "It is now under Deleted Notes, on this computer only, with the changes you had \
                 not sent. Text you were typing is under File > Show Recovered Texts."
            )
        }
        _ => {
            tr!(
                "They are now under Deleted Notes, on this computer only, with the changes you \
                 had not sent. Text you were typing is under File > Show Recovered Texts."
            )
        }
    };
    let toast = Toast::new(ToastKind::Error, text).description(place);
    let toast = with_command(toast, tr!("Show Deleted Notes"), "sync.open-deleted", cx);
    workspace.show_toast(toast, cx);
}

fn with_command(toast: Toast, label: Text, command: &str, cx: &App) -> Toast {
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
