use editor::{Decoration, DecorationSet, EditorEvent, MarkStyle};
use gpui::{App, AppContext, Context, Entity, Subscription, UnderlineStyle, Window, px};
use ui::ThemeContext;
use workspace::ShownNote;

use crate::NoteComments;

/// The marks of the comments in one view of a note.
pub struct Marks {
    note: ShownNote,
    comments: Entity<NoteComments>,
    _subscriptions: [Subscription; 2],
}

impl Marks {
    pub(crate) fn attach(note: ShownNote, _: &mut Window, cx: &mut App) -> Entity<Self> {
        let comments = NoteComments::of(&note.vault, &note.document, cx);
        let editor = note.preview.read(cx).editor().clone();
        cx.new(|cx| {
            let this = Self {
                _subscriptions: [
                    cx.observe(&comments, |this: &mut Self, _, cx| this.show(cx)),
                    cx.subscribe(&editor, |this, editor, event, cx| {
                        if matches!(event, EditorEvent::SelectionsChanged) {
                            let selection = editor.read(cx).selections().primary();
                            this.comments.update(cx, |comments, cx| {
                                comments.set_current(comments.thread_at(&selection), cx);
                            });
                        }
                    }),
                ],
                note,
                comments,
            };
            this.show(cx);
            this
        })
    }

    fn show(&self, cx: &mut Context<Self>) {
        let colors = &cx.theme().colors;
        let style = |is_current: bool| {
            let mut style = MarkStyle {
                corner_radius: px(2.),
                ..MarkStyle::default()
            };
            style.text.background_color = Some(colors.accent_subtle);
            style.text.underline = Some(UnderlineStyle {
                thickness: px(if is_current { 2. } else { 1. }),
                color: Some(colors.accent),
                wavy: false,
            });
            style
        };
        let comments = self.comments.read(cx);
        let threads = comments.marked().map(|(thread, place)| {
            let is_current = comments.current() == Some(thread);
            Decoration::mark(place, style(is_current))
        });
        let draft = comments.draft().filter(|draft| !draft.is_empty());
        let draft = draft.map(|draft| Decoration::mark(draft.clone(), style(true)));
        let editor = self.note.preview.read(cx).editor().clone();
        let text = editor.read(cx).buffer().read(cx).snapshot();
        match DecorationSet::new(&text, threads.chain(draft)) {
            Ok(marks) => editor.update(cx, |editor, cx| {
                editor.set_decorations(self.note.layer, marks, cx);
            }),
            Err(error) => log::error!("the marks of the comments cannot show: {error}"),
        }
    }
}
