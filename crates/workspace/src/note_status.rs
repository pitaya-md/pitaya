use editor::EditorEvent;
use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Subscription, Window, div,
};
use language::tr;
use markdown_ui::NoteMode;
use ui::Label;

use crate::{
    item::ActiveItem,
    note_view::NoteView,
    status_bar::{StatusItem, StatusItemKind, StatusPlace},
};

/// The line and column of the caret in the status bar.
#[derive(Default)]
pub struct NoteStatus {
    note: Option<ShownNote>,
}

struct ShownNote {
    view: Entity<NoteView>,
    _changes: [Subscription; 2],
}

impl NoteStatus {
    pub const ID: &'static str = "note";

    pub(crate) fn kind() -> StatusItemKind {
        StatusItemKind::new(Self::ID, StatusPlace::End, |_, _, cx: &mut App| {
            cx.new(|_| Self::default())
        })
    }

    /// Where the caret is in the file. Nothing while the note shows for reading, without a caret.
    pub fn place(&self, cx: &App) -> Option<SharedString> {
        let note = self.note.as_ref()?.view.read(cx);
        if note.mode(cx) == Some(NoteMode::Reading) {
            return None;
        }
        let editor = note.editor().read(cx);
        let text = editor.snapshot();
        let caret = editor.selections().primary().head;
        let row = text.row_at(caret);
        let before = text.slice(text.line_range(row).start..caret);
        let column = before.chars().count();
        Some(tr!("Ln {row}, Col {column}", row = row + 1, column = column + 1).into())
    }
}

impl StatusItem for NoteStatus {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = active.and_then(|active| active.item.as_ref());
        let view = item.and_then(|item| item.downcast::<NoteView>());
        if view.as_ref() != self.note.as_ref().map(|note| &note.view) {
            self.note = view.map(|view| {
                let editor = view.read(cx).editor().clone();
                ShownNote {
                    _changes: [
                        cx.subscribe(&editor, |_, _, event, cx| {
                            if matches!(event, EditorEvent::SelectionsChanged) {
                                cx.notify();
                            }
                        }),
                        cx.observe(&view, |_, _, cx| cx.notify()),
                    ],
                    view,
                }
            });
        }
        cx.notify();
    }
}

impl Render for NoteStatus {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let place = self.place(cx);
        div()
            .debug_selector(|| "note-status".into())
            .children(place.map(Label::status_item))
    }
}
