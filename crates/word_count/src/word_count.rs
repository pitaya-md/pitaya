//! The words and characters of the open note, or of the selection, in the status bar.

mod count;

use std::{ops::Range, time::Duration};

use editor::{BufferEvent, Editor, EditorEvent, Snapshot};
use gpui::{
    App, AppContext, Context, Entity, IntoElement, Render, SharedString, Subscription, Task, Window,
};
use language::tr;
use ui::Label;
use workspace::{
    ActiveItem, IdTaken, NoteView, StatusItem, StatusItemKind, StatusItemKinds, StatusPlace,
};

pub use count::Count;

language::translations!();

/// How long the user rests before the count follows.
const DELAY: Duration = Duration::from_millis(200);

/// Adds the count to the status bar. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    let kind = StatusItemKind::new(WordCount::ID, StatusPlace::End, |_, _, cx| {
        cx.new(|_| WordCount::default())
    })
    .show_while_writing();
    StatusItemKinds::add(kind, cx)
}

#[derive(Default)]
pub struct WordCount {
    note: Option<CountedNote>,
    text: Option<SharedString>,
    counting: Option<Task<()>>,
}

struct CountedNote {
    editor: Entity<Editor>,
    /// Whether the count on screen is about a selection.
    is_selection: bool,
    _subscriptions: [Subscription; 2],
}

fn selected(editor: &Editor) -> Vec<Range<usize>> {
    let selections = editor.selections().iter();
    let ranges = selections.map(|selection| selection.range());
    ranges.filter(|range| !range.is_empty()).collect()
}

fn describe(text: &Snapshot, selected: &[Range<usize>]) -> String {
    if selected.is_empty() {
        return Count::of_note(&text.slice(0..text.len())).to_string();
    }
    let counts = selected
        .iter()
        .map(|range| Count::of(&text.slice(range.clone())));
    let count = counts.fold(Count::default(), |sum, count| sum + count);
    tr!("{count} selected")
}

impl WordCount {
    pub const ID: &'static str = "words";

    /// What the status bar says. Nothing when the open tab is not a note.
    pub fn text(&self) -> Option<&SharedString> {
        self.text.as_ref()
    }

    fn count(&mut self, delay: Duration, cx: &mut Context<Self>) {
        let Some(note) = &mut self.note else {
            return;
        };
        let editor = note.editor.read(cx);
        note.is_selection = !selected(editor).is_empty();
        let editor = note.editor.downgrade();
        let timer = cx.background_executor().timer(delay);
        self.counting = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let read = editor.read_with(cx, |editor, _| {
                (editor.snapshot().clone(), selected(editor))
            });
            let Ok((text, selected)) = read else {
                return;
            };
            let counted = cx.background_spawn(async move { describe(&text, &selected) });
            let counted = counted.await;
            this.update(cx, |this, cx| {
                this.text = Some(counted.into());
                cx.notify();
            })
            .ok();
        }));
    }

    /// Moving the caret changes no count.
    fn follow_selection(&mut self, cx: &mut Context<Self>) {
        let had_selection = self.note.as_ref().is_some_and(|note| note.is_selection);
        let editor = self.note.as_ref().map(|note| note.editor.read(cx));
        let has_selection = editor.is_some_and(|editor| !selected(editor).is_empty());
        if had_selection || has_selection {
            self.count(DELAY, cx);
        }
    }
}

impl StatusItem for WordCount {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = active.and_then(|active| active.item.as_ref());
        let note = item.and_then(|item| item.downcast::<NoteView>());
        let note = note.filter(|note| {
            let document = note.read(cx).document().read(cx);
            document.path().is_markdown()
        });
        let editor = note.map(|note| note.read(cx).editor().clone());
        let known = self.note.as_ref().map(|note| &note.editor);
        if editor.as_ref() == known {
            return;
        }
        self.note = editor.map(|editor| {
            let buffer = editor.read(cx).buffer().clone();
            CountedNote {
                _subscriptions: [
                    cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                        this.count(DELAY, cx);
                    }),
                    cx.subscribe(&editor, |this, _, event, cx| {
                        if matches!(event, EditorEvent::SelectionsChanged) {
                            this.follow_selection(cx);
                        }
                    }),
                ],
                editor,
                is_selection: false,
            }
        });
        if self.note.is_none() {
            self.text = None;
            self.counting = None;
        }
        self.count(Duration::ZERO, cx);
        cx.notify();
    }
}

impl Render for WordCount {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let text = self.text.clone().unwrap_or_default();
        Label::status_item(text)
    }
}
