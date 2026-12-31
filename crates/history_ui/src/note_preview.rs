use std::sync::Arc;

use editor::{Buffer, Editor, EditorStyle};
use gpui::{
    AppContext, Context, Edges, Entity, IntoElement, ParentElement, Pixels, Render, Styled, Window,
    div, px, transparent_black,
};
use markdown_ui::{LivePreview, MarkdownStyle};
use theme::Theme;
use ui::ThemeContext;

const PADDING: Edges<Pixels> = Edges {
    top: px(20.),
    right: px(24.),
    bottom: px(20.),
    left: px(24.),
};

/// The look of a note without the page around it, for text on a sheet of the dialog.
fn without_page(style: &MarkdownStyle) -> EditorStyle {
    EditorStyle {
        background: transparent_black().into(),
        padding: PADDING,
        max_text_width: None,
        ..style.editor_style().clone()
    }
}

/// Shows a text as Reading View does. Nobody can change it here.
pub struct NotePreview {
    editor: Entity<Editor>,
    /// Only for Markdown. Other text shows as it is.
    preview: Option<Entity<LivePreview>>,
    theme: Arc<Theme>,
}

impl NotePreview {
    pub fn new(text: &str, is_markdown: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = cx.theme().source().clone();
        let style = Arc::new(MarkdownStyle::new(&theme, cx));
        let buffer = cx.new(|_| Buffer::new(text));
        let look = without_page(&style);
        let editor = cx.new(|cx| Editor::new(buffer, look.clone(), window, cx));
        let preview =
            is_markdown.then(|| cx.new(|cx| LivePreview::new(editor.clone(), style, |_| None, cx)));
        editor.update(cx, |editor, cx| {
            editor.set_style(look, cx);
            editor.set_read_only(true);
            editor.set_reading(true, cx);
        });
        Self {
            editor,
            preview,
            theme,
        }
    }

    fn follow_theme(&mut self, cx: &mut Context<Self>) {
        let theme = cx.theme().source().clone();
        if Arc::ptr_eq(&theme, &self.theme) {
            return;
        }
        let style = Arc::new(MarkdownStyle::new(&theme, cx));
        self.theme = theme;
        let look = without_page(&style);
        if let Some(preview) = &self.preview {
            preview.update(cx, |preview, cx| preview.set_style(style, cx));
        }
        self.editor
            .update(cx, |editor, cx| editor.set_style(look, cx));
    }
}

impl Render for NotePreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_theme(cx);
        div().size_full().child(self.editor.clone())
    }
}
