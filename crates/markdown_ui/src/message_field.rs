use std::{ops::Range, rc::Rc};

use editor::{
    Buffer, EditKind, Editor, EditorStyle, Selection,
    actions::{InsertNewline, InsertTab, KeepPrimarySelection},
};
use gpui::{
    App, AppContext, Context, Edges, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Rems, Render, SharedString, Styled,
    Subscription, TextStyle, Window, div,
};
use ui::{ThemeContext, rems_from_px};

use crate::{NoteEditor, SuggestionSource, actions::StartNewLine};

const LINE_HEIGHT: Rems = rems_from_px(18.);
const TALLEST: Rems = rems_from_px(180.);
/// The heights of a field for a whole text.
const LONG: Range<Rems> = rems_from_px(108.)..rems_from_px(396.);

/// Text of several lines that `enter` sends, such as a comment. It grows with its text up to a height
/// and has no frame of its own.
pub struct MessageField {
    heights: Range<Rems>,
    placeholder: SharedString,
    editor: Entity<Editor>,
    writing: Entity<NoteEditor>,
    _changes: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageFieldEvent {
    Submitted,
    Cancelled,
}

impl EventEmitter<MessageFieldEvent> for MessageField {}

impl MessageField {
    /// `label` names the field to assistive technology.
    pub fn new(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = Self::for_text(label, text, window, cx);
        let submit = cx.weak_entity();
        this.editor.update(cx, |editor, cx| {
            editor.on_action(
                move |_: &InsertNewline, _, cx| {
                    let submitted = MessageFieldEvent::Submitted;
                    submit.update(cx, |_, cx| cx.emit(submitted)).ok();
                },
                cx,
            );
        });
        Self {
            heights: LINE_HEIGHT..TALLEST,
            placeholder: placeholder.into(),
            ..this
        }
    }

    /// For a text of its own, such as a note, in which `enter` starts a line. Only a button sends it.
    pub fn for_text(
        label: impl Into<SharedString>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let buffer = cx.new(|_| Buffer::new(text));
        let style = style(cx);
        let editor = cx.new(|cx| Editor::new(buffer, style, window, cx));
        let writing = cx.new(|cx| NoteEditor::new(editor.clone(), None, window, cx));
        let this = cx.weak_entity();
        editor.update(cx, |editor, cx| {
            editor.set_name(label.into(), cx);
            editor.set_selections(Selection::caret(text.len()), cx);
            editor.on_action(
                move |_: &KeepPrimarySelection, _, cx| {
                    let cancelled = MessageFieldEvent::Cancelled;
                    this.update(cx, |_, cx| cx.emit(cancelled)).ok();
                },
                cx,
            );
            editor.on_action(|_: &InsertTab, window, cx| window.focus_next(cx), cx);
        });
        Self {
            heights: LONG,
            placeholder: SharedString::default(),
            _changes: cx.observe(&editor, |_, _, cx| cx.notify()),
            editor,
            writing,
        }
    }

    pub fn add_suggestions(&mut self, source: &Rc<dyn SuggestionSource>, cx: &mut Context<Self>) {
        self.writing
            .update(cx, |writing, cx| writing.add_suggestions(source, cx));
    }

    pub fn text(&self, cx: &App) -> String {
        self.editor.read(cx).snapshot().to_string()
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.editor.read(cx).snapshot().is_empty()
    }

    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.select_all(cx);
            editor.insert(text, EditKind::Other, cx);
        });
    }
}

fn style(cx: &App) -> EditorStyle {
    let theme = cx.theme();
    let font = &theme.fonts.ui;
    EditorStyle {
        text: TextStyle {
            color: theme.colors.text,
            font_family: font.family.clone(),
            font_fallbacks: Some(font.fallbacks.clone()),
            font_size: theme.metrics.font_size.into(),
            line_height: LINE_HEIGHT.into(),
            ..TextStyle::default()
        },
        caret: theme.colors.caret,
        selection: theme.colors.selection,
        padding: Edges::default(),
        ..EditorStyle::default()
    }
}

impl Focusable for MessageField {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for MessageField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = style(cx);
        if *self.editor.read(cx).style() != style {
            self.editor
                .update(cx, |editor, cx| editor.set_style(style, cx));
        }
        let theme = cx.theme();
        let height = self.editor.read(cx).content_height();
        let height = height
            .max(self.heights.start.to_pixels(window.rem_size()))
            .min(self.heights.end.to_pixels(window.rem_size()));
        let placeholder = self.is_empty(cx).then(|| {
            div()
                .absolute()
                .inset_0()
                .truncate()
                .line_height(LINE_HEIGHT)
                .text_size(theme.metrics.font_size)
                .text_color(theme.colors.text_placeholder)
                .child(self.placeholder.clone())
        });
        div()
            .key_context("MessageField")
            .on_action(cx.listener(|this, _: &StartNewLine, _, cx| {
                this.editor
                    .update(cx, |editor, cx| editor.insert("\n", EditKind::Typing, cx));
            }))
            .relative()
            .w_full()
            .h(height)
            .children(placeholder)
            .child(self.writing.clone())
    }
}
