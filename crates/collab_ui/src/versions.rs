//! Tells the person when what they wrote in a note is only in its history.

use gpui::{App, Context};
use history_ui::NoteHistory;
use sync_ui::{VaultSync, VersionKept};
use ui::{Toast, ToastKind};
use vault::VaultPath;
use workspace::{Workspace, note_title};

pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<Workspace>(|workspace, _, cx| {
        let sync = VaultSync::of(workspace.vault(), cx);
        cx.subscribe(&sync, |workspace, _, VersionKept(note), cx| {
            show(note.clone(), workspace, cx);
        })
        .detach();
    })
    .detach();
}

/// Stays until the person dismisses it, because it can come while they are away.
fn show(note: VaultPath, workspace: &Workspace, cx: &mut Context<Workspace>) {
    let title = format!("“{}” has another version", note_title(&note));
    let this = cx.weak_entity();
    let toast = Toast::new(ToastKind::Error, title)
        .description("Others changed it while you were not connected. Your text is in the history.")
        .action("Show History", move |window, cx| {
            this.update(cx, |workspace, cx| {
                workspace.open_path(note.clone(), None, window, cx);
                NoteHistory::show(note.clone(), workspace, window, cx);
            })
            .ok();
        });
    workspace.show_toast(toast, cx);
}
