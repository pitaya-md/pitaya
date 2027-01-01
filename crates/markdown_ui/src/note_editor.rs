//! A note with the tools for writing in it.

use crate::{
    LivePreview,
    actions::{
        Find, FindAndReplace, FindNext, FindPrevious, NOTE_KEY_CONTEXT, ToggleReading,
        ToggleSource, UseSelectionForFind,
    },
    find_bar::{Direction, FindBar},
    selection_bar::SelectionBar,
    suggest::{SuggestionSource, Suggestions},
    suggestion_list::{SuggestionList, replace},
    text_menu::TextMenu,
};
use editor::{EditError, Editor, actions::KeepPrimarySelection};
use gpui::{
    AnyElement, AnyView, App, AppContext, AvailableSpace, ContentMask, Context, Entity,
    FocusHandle, Focusable, InteractiveElement, IntoElement, ParentElement, Pixels, Render, Styled,
    Subscription, Window, canvas, div, point, prelude::FluentBuilder, px,
};
use note_text::pairs;
use std::{ops::Range, rc::Rc};

/// The ways to show a note.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum NoteMode {
    /// For writing, with the syntax only where the cursor is.
    #[default]
    LivePreview,
    /// With no syntax and no cursor.
    Reading,
    /// For writing, with all of the Markdown as it is.
    Source,
}

impl NoteMode {
    /// The mode after a switch for `mode`: that one, or Live Preview when it is on already.
    pub fn toggled(self, mode: Self) -> Self {
        if self == mode {
            Self::LivePreview
        } else {
            mode
        }
    }
}

/// Shows an editor with the find bar over it, suggestions at the caret, and formatting at the
/// selected text.
///
/// It works on any text, and knows Markdown when the editor has a [`LivePreview`].
pub struct NoteEditor {
    editor: Entity<Editor>,
    preview: Option<Entity<LivePreview>>,
    find_bar: Entity<FindBar>,
    suggestions: Entity<SuggestionList>,
    selection_bar: Entity<SelectionBar>,
    pub(crate) text_menu: TextMenu,
    header: Option<(AnyView, FocusHandle)>,
    /// How much of the top something outside covers.
    _subscriptions: [Subscription; 3],
}

impl NoteEditor {
    pub fn new(
        editor: Entity<Editor>,
        preview: Option<Entity<LivePreview>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if preview.is_none() {
            editor.update(cx, |editor, _| editor.set_pairs(|_, _| pairs::PLAIN));
        }
        let find_bar = cx.new(|cx| FindBar::new(editor.clone(), window, cx));
        let suggestions = {
            let (editor, preview) = (editor.clone(), preview.clone());
            cx.new(|cx| SuggestionList::new(editor, preview, window, cx))
        };
        let selection_bar = cx.new(|cx| SelectionBar::new(editor.clone(), cx));
        Self {
            _subscriptions: [
                cx.observe(&find_bar, |_, _, cx| cx.notify()),
                cx.observe(&suggestions, |_, _, cx| cx.notify()),
                cx.observe(&selection_bar, |_, _, cx| cx.notify()),
            ],
            editor,
            preview,
            find_bar,
            suggestions,
            selection_bar,
            text_menu: TextMenu::default(),
            header: None,
        }
    }

    /// Shows a view above the first line, which scrolls with the text. The style of the text leaves
    /// room for it with [`EditorStyle::padding`](editor::EditorStyle::padding). While the focus is
    /// in the view it stays there when it scrolls away, so that it does not lose the focus.
    pub fn set_header(
        &mut self,
        header: impl Into<AnyView>,
        focus: FocusHandle,
        cx: &mut Context<Self>,
    ) {
        self.header = Some((header.into(), focus));
        cx.notify();
    }

    /// The header, once the editor before it in the same view has scrolled.
    fn header_layer(&self, covered_top: Pixels) -> Option<impl IntoElement + use<>> {
        let ((header, focus), editor) = (self.header.clone()?, self.editor.clone());
        let layer = canvas(
            move |bounds, window, cx| {
                let editor = editor.read(cx);
                let scroll_top = editor.scroll_top();
                if scroll_top >= editor.style().padding.top && !focus.contains_focused(window, cx) {
                    return None;
                }
                let origin = bounds.origin + point(px(0.), covered_top - scroll_top);
                let mut header = header.into_any_element();
                let available = bounds.size.map(AvailableSpace::Definite);
                window.with_content_mask(Some(ContentMask { bounds }), |window| {
                    header.prepaint_as_root(origin, available, window, cx);
                });
                Some((header, bounds))
            },
            |_, header: Option<(AnyElement, _)>, window, cx| {
                if let Some((mut header, bounds)) = header {
                    window.with_content_mask(Some(ContentMask { bounds }), |window| {
                        header.paint(window, cx);
                    });
                }
            },
        );
        Some(layer.absolute().inset_0())
    }

    pub fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    pub fn preview(&self) -> Option<&Entity<LivePreview>> {
        self.preview.as_ref()
    }

    /// Asks a source for suggestions while the user types, after the sources that are there. The
    /// source goes away when nobody else holds it.
    pub fn add_suggestions(&mut self, source: &Rc<dyn SuggestionSource>, cx: &mut Context<Self>) {
        self.suggestions
            .update(cx, |suggestions, _| suggestions.add_source(source));
    }

    /// Shows a bar with formatting at the selected text, or not. It is off at first.
    pub fn set_selection_bar(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.selection_bar
            .update(cx, |bar, cx| bar.set_on(is_on, cx));
    }

    pub(crate) fn dismiss_selection_bar(&self, window: &Window, cx: &mut Context<Self>) {
        self.selection_bar
            .update(cx, |bar, cx| bar.dismiss(window, cx));
    }

    /// What the list at the caret shows, while it is open.
    pub fn suggestions<'a>(&self, cx: &'a App) -> Option<&'a Suggestions> {
        self.suggestions.read(cx).open()
    }

    /// Puts text in the place of a range, with the caret after it, as taking a suggestion does.
    pub fn replace(
        &mut self,
        range: Range<usize>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        replace(&self.editor, range, text, Vec::new(), cx)
    }

    pub fn mode(&self, cx: &App) -> NoteMode {
        let editor = self.editor.read(cx);
        if editor.is_reading() {
            NoteMode::Reading
        } else if editor.is_source() {
            NoteMode::Source
        } else {
            NoteMode::LivePreview
        }
    }

    /// Changes how the note shows. Text without a preview always shows as it is.
    pub fn set_mode(&mut self, mode: NoteMode, cx: &mut Context<Self>) {
        if self.preview.is_none() {
            return;
        }
        self.editor.update(cx, |editor, cx| {
            editor.set_source(mode == NoteMode::Source, cx);
            editor.set_reading(mode == NoteMode::Reading, cx);
        });
        if let Some(preview) = &self.preview {
            preview.update(cx, |preview, cx| preview.show(cx));
        }
        cx.notify();
    }

    fn toggle(&mut self, mode: NoteMode, cx: &mut Context<Self>) {
        if self.preview.is_none() {
            cx.propagate();
            return;
        }
        self.set_mode(self.mode(cx).toggled(mode), cx);
    }

    fn with_find_actions(&self, root: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        macro_rules! on {
            ($root:expr; $($action:ty => |$bar:ident, $window:ident, $cx:ident| $do:expr;)*) => {
                $root$(.on_action(cx.listener(|this, _: &$action, $window, cx| {
                    this.find_bar.update(cx, |$bar, $cx| $do);
                })))*
            };
        }
        on! {
            root;
            Find => |bar, window, cx| bar.open(false, window, cx);
            FindAndReplace => |bar, window, cx| bar.open(true, window, cx);
            FindNext => |bar, _window, cx| bar.step(Direction::Next, cx);
            FindPrevious => |bar, _window, cx| bar.step(Direction::Previous, cx);
            UseSelectionForFind => |bar, _window, cx| bar.use_selection(cx);
        }
    }
}

impl Focusable for NoteEditor {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for NoteEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let find_bar = self.find_bar.read(cx);
        let is_finding = find_bar.is_open();
        let is_suggesting = self.suggestions(cx).is_some();
        let covered_top = find_bar.height(cx);
        let is_selecting = !is_suggesting && self.selection_bar.read(cx).shows(window, cx);
        self.editor
            .update(cx, |editor, cx| editor.set_covered_top(covered_top, cx));
        let root = div().relative().size_full().key_context(NOTE_KEY_CONTEXT);
        let root = self.with_find_actions(root, cx);
        SuggestionList::with_keys(root, &self.suggestions)
            .capture_action(cx.listener(|this, _: &KeepPrimarySelection, window, cx| {
                this.dismiss_selection_bar(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleReading, _, cx| {
                this.toggle(NoteMode::Reading, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSource, _, cx| {
                this.toggle(NoteMode::Source, cx);
            }))
            .child(self.text_with_menu(cx))
            .children(self.header_layer(covered_top))
            .when(is_selecting, |root| {
                root.child(SelectionBar::layer(&self.selection_bar, covered_top))
            })
            .when(is_suggesting, |root| {
                root.child(SuggestionList::layer(&self.suggestions))
            })
            .when(is_finding, |root| {
                let bar = div().absolute().top_0().left_0().w_full();
                root.child(bar.child(self.find_bar.clone()))
            })
    }
}
