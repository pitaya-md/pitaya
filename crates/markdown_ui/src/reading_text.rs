use std::sync::Arc;

use editor::{Buffer, Editor};
use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Resource, SharedString,
    Styled, Subscription, Window, div,
};
use theme::Theme;
use ui::ThemeContext;

use crate::{LinkTarget, LivePreview, MarkdownStyle, OpenLink};

/// Markdown that is no note, such as a README, as Reading View shows a note. It is as high as its
/// text and has no space around it. Links to the web open in the browser.
pub struct ReadingText {
    text: SharedString,
    editor: Entity<Editor>,
    preview: Entity<LivePreview>,
    theme: Arc<Theme>,
    is_interface: bool,
    _subscriptions: [Subscription; 2],
}

impl ReadingText {
    pub fn new(text: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::with_pictures(text, |_| None, window, cx)
    }

    /// As large as the text of the interface, for a panel. It never shows a picture.
    pub fn for_interface(text: SharedString, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(text, |_| None, true, window, cx)
    }

    /// `find` gives the picture that a destination in the text means.
    pub fn with_pictures(
        text: SharedString,
        find: impl Fn(&str) -> Option<Resource> + Send + Sync + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(text, find, false, window, cx)
    }

    fn build(
        text: SharedString,
        find: impl Fn(&str) -> Option<Resource> + Send + Sync + 'static,
        is_interface: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = cx.theme().source().clone();
        let style = style(&theme, is_interface, cx);
        let buffer = cx.new(|_| Buffer::new(&text));
        let editor = cx.new(|cx| Editor::new(buffer, style.editor_style().clone(), window, cx));
        let preview = cx.new(|cx| LivePreview::new(editor.clone(), style, find, cx));
        editor.update(cx, |editor, cx| {
            editor.set_read_only(true);
            editor.set_reading(true, cx);
        });
        let subscriptions = [
            cx.observe(&editor, |_, _, cx| cx.notify()),
            cx.subscribe(&preview, |_, _, OpenLink { target, .. }, cx| {
                if let LinkTarget::Destination(address) = target
                    && ["https://", "http://", "mailto:"]
                        .iter()
                        .any(|scheme| address.starts_with(scheme))
                {
                    cx.open_url(address);
                }
            }),
        ];
        Self {
            text,
            editor,
            preview,
            theme,
            is_interface,
            _subscriptions: subscriptions,
        }
    }

    pub fn preview(&self) -> &Entity<LivePreview> {
        &self.preview
    }

    pub fn text(&self) -> &SharedString {
        &self.text
    }

    /// Changes only what differs after the common start, for a text that still grows.
    pub fn set_text(&mut self, text: SharedString, cx: &mut Context<Self>) {
        if self.text == text {
            return;
        }
        let same = self.text.chars().zip(text.chars());
        let same = same.take_while(|(old, new)| old == new);
        let start = same.map(|(letter, _)| letter.len_utf8()).sum::<usize>();
        let end = self.text.len();
        let buffer = self.editor.read(cx).buffer().clone();
        let edited = buffer.update(cx, |buffer, cx| {
            buffer.edit([(start..end, &text[start..])], cx)
        });
        if let Err(error) = edited {
            log::error!("a text for reading could not change: {error}");
            return;
        }
        self.text = text;
        cx.notify();
    }
}

fn style(theme: &Theme, is_interface: bool, cx: &App) -> Arc<MarkdownStyle> {
    let style = match is_interface {
        true => MarkdownStyle::for_interface(theme, cx),
        false => MarkdownStyle::new(theme, cx),
    };
    Arc::new(style.without_gutter())
}

impl Render for ReadingText {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().source().clone();
        if !Arc::ptr_eq(&theme, &self.theme) {
            let style = style(&theme, self.is_interface, cx);
            self.theme = theme;
            self.preview
                .update(cx, |preview, cx| preview.set_style(style, cx));
        }
        let height = self.editor.read(cx).content_height();
        // The editor knows its height only after it drew once at this width.
        cx.on_next_frame(window, move |this, _, cx| {
            if this.editor.read(cx).content_height() != height {
                cx.notify();
            }
        });
        div().w_full().h(height).child(self.editor.clone())
    }
}
