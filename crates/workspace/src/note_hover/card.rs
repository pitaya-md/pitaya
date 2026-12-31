use std::{cell::Cell, rc::Rc, sync::Arc};

use editor::{Buffer, Editor};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Edges, Entity, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString, Styled,
    Subscription, WeakEntity, Window, canvas, div, prelude::FluentBuilder, px, transparent_black,
};
use markdown_ui::{LivePreview, MarkdownStyle, OpenLink};
use ui::{Label, LabelSize, ThemeContext, Tone, menu_surface, rems_from_px};
use vault::VaultPath;

use super::text::NoteText;
use crate::{
    look::NoteStyle,
    note_view::{find_image, title},
    open_vault::OpenVault,
    workspace_view::Workspace,
};

const WIDTH: f32 = 420.;
const MOST_HEIGHT: Pixels = px(320.);
const PADDING: Edges<Pixels> = Edges {
    top: px(4.),
    right: px(16.),
    bottom: px(14.),
    left: px(16.),
};

/// The start of a note as Reading View shows it, for a card as high as its text.
pub(super) struct NoteCard {
    path: VaultPath,
    /// `None` for a note without text.
    text: Option<Entity<Editor>>,
    /// `None` until the text is laid out. The card does not show before.
    height: Option<Pixels>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    _preview: Option<(Entity<LivePreview>, Subscription)>,
}

impl NoteCard {
    pub fn new(
        note: NoteText,
        vault: &Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut card = Self {
            path: note.path.clone(),
            text: None,
            height: None,
            bounds: Rc::default(),
            _preview: None,
        };
        if note.is_empty() {
            return card;
        }
        let open = vault.read(cx);
        let (files, config) = (open.vault().clone(), open.config().read(cx));
        let settings = config.settings.read(cx).get().editor.clone();
        let style = NoteStyle::get(&settings, Pixels::ZERO, cx);
        let style = MarkdownStyle::clone(&style).with_editor_style(|style| {
            style.background = transparent_black().into();
            style.padding = PADDING;
            style.max_text_width = None;
            style.line_numbers = None;
            style.wraps = true;
        });
        let style = Arc::new(style);
        let buffer = cx.new(|_| Buffer::new(&note.text));
        let editor = cx.new(|cx| Editor::new(buffer, style.editor_style().clone(), window, cx));
        let from = note.path.clone();
        let find = move |destination: &str| find_image(&files, &from, destination);
        let preview = cx.new(|cx| LivePreview::new(editor.clone(), style, find, cx));
        editor.update(cx, |editor, cx| {
            editor.set_read_only(true);
            editor.set_reading(true, cx);
        });
        let from = note.path;
        let opened = cx.subscribe_in(
            &preview,
            window,
            move |_, _, link: &OpenLink, window, cx| {
                let (from, link, workspace) = (from.clone(), link.clone(), workspace.clone());
                window.defer(cx, move |window, cx| {
                    workspace
                        .update(cx, |workspace, cx| {
                            workspace.open_link_of_preview(from, link, window, cx);
                        })
                        .ok();
                });
            },
        );
        card.text = Some(editor);
        card._preview = Some((preview, opened));
        card
    }

    /// Where the card is in the window.
    pub fn bounds(&self) -> Bounds<Pixels> {
        self.bounds.get()
    }

    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        let text = self.text.as_ref();
        text.is_some_and(|text| text.focus_handle(cx).contains_focused(window, cx))
    }

    fn body(&self, editor: &Entity<Editor>, cx: &Context<Self>) -> AnyElement {
        let (this, text) = (cx.weak_entity(), editor.clone());
        let measure = canvas(
            move |_, window, cx| {
                let height = text.read(cx).content_height().min(MOST_HEIGHT);
                window.defer(cx, move |_, cx| {
                    this.update(cx, |this, cx| {
                        if this.height != Some(height) {
                            this.height = Some(height);
                            cx.notify();
                        }
                    })
                    .ok();
                });
            },
            |_, (), _, _| {},
        );
        div()
            .relative()
            .w_full()
            .h(self.height.unwrap_or(MOST_HEIGHT))
            .child(editor.clone())
            .child(measure.absolute().size_0())
            .into_any_element()
    }
}

impl Render for NoteCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = self.path.parent().filter(|folder| !folder.is_root());
        let folder = folder.map(|folder| SharedString::from(folder.as_str().to_owned()));
        let head = div()
            .flex()
            .items_baseline()
            .gap(rems_from_px(8.))
            .px(PADDING.left)
            .pt(rems_from_px(10.))
            .pb(rems_from_px(4.))
            .child(Label::new(title(&self.path).to_owned()).weight(FontWeight::SEMIBOLD))
            .children(folder.map(|folder| {
                let folder = Label::new(folder).size(LabelSize::Small);
                folder.tone(Tone::Muted)
            }));
        let body = match &self.text {
            Some(text) => self.body(text, cx),
            None => div()
                .px(PADDING.left)
                .pb(PADDING.bottom)
                .child(Label::new("This note is empty").tone(Tone::Muted))
                .into_any_element(),
        };
        let is_waiting = self.text.is_some() && self.height.is_none();
        let bounds = self.bounds.clone();
        let place = canvas(move |now, _, _| bounds.set(now), |_, (), _, _| {});
        let surface = div()
            .id("note-preview")
            .debug_selector(|| "note-preview".into())
            .relative()
            .flex()
            .flex_col()
            .w(rems_from_px(WIDTH))
            .overflow_hidden()
            .text_size(cx.theme().metrics.font_size);
        menu_surface(surface, cx)
            .p_0()
            .when(is_waiting, |card| card.invisible())
            .child(head)
            .child(body)
            .child(place.absolute().inset_0().size_full())
    }
}
