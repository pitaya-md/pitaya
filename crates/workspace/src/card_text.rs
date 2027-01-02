use std::sync::Arc;

use editor::{Buffer, Editor, Selection};
use gpui::{
    App, AppContext, Context, Edges, Entity, FocusHandle, Focusable, IntoElement, ParentElement,
    Pixels, Render, Styled, Subscription, WeakEntity, Window, div, transparent_black,
};
use markdown_ui::{LivePreview, MarkdownStyle, OpenLink};
use vault::VaultPath;

use crate::{
    look::NoteStyle, note_view::find_image, open_vault::OpenVault, workspace_view::Workspace,
};

/// Markdown in a card, as Reading View shows a note, without the name and the properties.
pub struct CardText {
    editor: Entity<Editor>,
    preview: Entity<LivePreview>,
    vault: Entity<OpenVault>,
    padding: Edges<Pixels>,
    zoom: f32,
    _subscriptions: [Subscription; 2],
}

impl CardText {
    /// Links and pictures in the text are seen from the file `from`. They open in `workspace`.
    pub fn new(
        text: &str,
        from: VaultPath,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        padding: Edges<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let style = style(&vault, padding, 1., cx);
        let files = vault.read(cx).vault().clone();
        let buffer = cx.new(|_| Buffer::new(text));
        let editor = cx.new(|cx| Editor::new(buffer, style.editor_style().clone(), window, cx));
        let seen_from = from.clone();
        let find = move |destination: &str| find_image(&files, &seen_from, destination);
        let preview = cx.new(|cx| LivePreview::new(editor.clone(), style, find, cx));
        editor.update(cx, |editor, cx| {
            editor.set_read_only(true);
            editor.set_reading(true, cx);
        });
        let open = move |_: &mut Self,
                         _: &Entity<LivePreview>,
                         link: &OpenLink,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let (from, link, workspace) = (from.clone(), link.clone(), workspace.clone());
            window.defer(cx, move |window, cx| {
                workspace
                    .update(cx, |workspace, cx| {
                        workspace.open_link_of_preview(from, link, window, cx);
                    })
                    .ok();
            });
        };
        let subscriptions = [
            cx.subscribe_in(&preview, window, open),
            cx.observe_global::<NoteStyle>(Self::restyle),
        ];
        Self {
            editor,
            preview,
            vault,
            padding,
            zoom: 1.,
            _subscriptions: subscriptions,
        }
    }

    /// The same, but the person can write in it, as in a note. The caret is behind the text.
    pub fn for_writing(
        text: &str,
        from: VaultPath,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        padding: Edges<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = Self::new(text, from, vault, workspace, padding, window, cx);
        this.editor.update(cx, |editor, cx| {
            editor.set_read_only(false);
            editor.set_reading(false, cx);
            editor.set_selections(Selection::caret(editor.snapshot().len()), cx);
        });
        this
    }

    pub fn editor(&self) -> &Entity<Editor> {
        &self.editor
    }

    /// Makes the text `zoom` times as large, and leaves `padding` around it.
    pub fn set_zoom(&mut self, zoom: f32, padding: Edges<Pixels>, cx: &mut Context<Self>) {
        if self.zoom != zoom || self.padding != padding {
            (self.zoom, self.padding) = (zoom, padding);
            self.restyle(cx);
        }
    }

    /// How high all of the text is, once it was laid out.
    pub fn content_height(&self, cx: &App) -> Pixels {
        self.editor.read(cx).content_height()
    }

    fn restyle(&mut self, cx: &mut Context<Self>) {
        let style = style(&self.vault, self.padding, self.zoom, cx);
        self.preview
            .update(cx, |preview, cx| preview.set_style(style, cx));
    }
}

fn style(
    vault: &Entity<OpenVault>,
    padding: Edges<Pixels>,
    zoom: f32,
    cx: &App,
) -> Arc<MarkdownStyle> {
    let settings = &vault.read(cx).settings(cx).editor;
    let style = NoteStyle::zoomed(settings, zoom, cx);
    let style = MarkdownStyle::clone(&style).with_editor_style(|style| {
        style.background = transparent_black().into();
        style.padding = padding;
        style.max_text_width = None;
        style.line_numbers = None;
        style.wraps = true;
    });
    Arc::new(style)
}

impl Focusable for CardText {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for CardText {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}
