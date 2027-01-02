//! Tells the person when what they wrote in a note is not in it any more.

use std::sync::Arc;

use gpui::{App, ClipboardItem, Context};
use history_ui::NoteHistory;
use language::tr;
use rustc_hash::FxHashMap;
use sync_ui::{TextSetAside, VaultSync};
use ui::{Toast, ToastId, ToastKind};
use vault::VaultPath;
use workspace::{Workspace, note_title};

pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<Workspace>(|workspace, _, cx| {
        let sync = VaultSync::of(workspace.vault(), cx);
        let mut unkept = FxHashMap::<Arc<str>, ToastId>::default();
        cx.subscribe(&sync, move |workspace, _, aside: &TextSetAside, cx| {
            let earlier = unkept.remove(&aside.text);
            if aside.is_kept {
                let toast = kept(aside.note.clone(), cx);
                workspace.replace_toast(earlier, toast, cx);
            } else {
                let shown = workspace.replace_toast(earlier, not_kept(aside), cx);
                unkept.insert(aside.text.clone(), shown);
            }
        })
        .detach();
    })
    .detach();
}

/// Stays until the person dismisses it, because it can come while they are away.
fn kept(note: VaultPath, cx: &Context<Workspace>) -> Toast {
    let title = tr!("“{note}” has another version", note = note_title(&note));
    let this = cx.weak_entity();
    Toast::new(ToastKind::Error, title)
        .description(tr!(
            "Others changed it while you were not connected. Your text is in the history."
        ))
        .action(tr!("Show History"), move |window, cx| {
            this.update(cx, |workspace, cx| {
                workspace.open_path(note.clone(), None, window, cx);
                NoteHistory::show(note.clone(), workspace, window, cx);
            })
            .ok();
        })
}

fn not_kept(aside: &TextSetAside) -> Toast {
    let title = tr!(
        "Your text of “{note}” is not saved",
        note = note_title(&aside.note)
    );
    let text = aside.text.to_string();
    Toast::new(ToastKind::Error, title)
        .description(tr!(
            "Others changed the note, and its history could not be written."
        ))
        .action(tr!("Copy Text"), move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
}
