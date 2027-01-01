//! Draws the links, code and classes that a plugin shows in place of a text.

use std::hash::{DefaultHasher, Hash, Hasher};

use editor::{MarkStyle, Widget, WidgetContext};
use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels,
    Refineable, SharedString, StatefulInteractiveElement, Styled, UnderlineStyle, WeakEntity,
    Window, div, px, size,
};
use markdown_ui::{LinkTarget, LivePreview, OpenLink};
use plugin_looks::ShownRun;
use theme::Hook;
use ui::{ThemeContext, ThemeFont, hsla};

use crate::marks::mark_style;

/// The thickness of the line under a link, in font sizes.
const LINK_UNDERLINE: Pixels = px(1.);

/// `place` counts the places in the note that show this text.
pub(crate) fn run_widget(
    place: usize,
    text: &SharedString,
    runs: Vec<ShownRun>,
    preview: WeakEntity<LivePreview>,
) -> Widget {
    let mut look = DefaultHasher::new();
    format!("{runs:?}").hash(&mut look);
    let key = SharedString::from(format!("plugin-runs-{place}-{:x}", look.finish()));
    let name = SharedString::from(format!("plugin-text-{place}-{text}"));
    let width = text.chars().count() as f32 * 8.;
    let widget = Widget::new(key, move |context, window, cx| {
        let selector = name.clone();
        let runs = runs.iter().enumerate();
        div()
            .debug_selector(move || selector.into())
            .flex()
            .items_baseline()
            .children(runs.map(|(index, run)| draw(index, run, &preview, context, window, cx)))
            .into_any_element()
    });
    widget.estimated_size(size(px(width), px(20.)))
}

fn draw(
    index: usize,
    run: &ShownRun,
    preview: &WeakEntity<LivePreview>,
    context: &WidgetContext,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let tokens = &theme.source().tokens.markdown;
    let font_size = context.text_style.font_size.to_pixels(window.rem_size());
    let mut part = div()
        .id(index)
        .flex_none()
        .whitespace_nowrap()
        .child(SharedString::from(run.text.clone()));
    if run.is_code {
        let size = tokens.code_font_size.resolve(font_size.into());
        let size = px(size.px) + font_size * (size.percent / 100.);
        part = part
            .theme_font(&theme.fonts.mono)
            .text_size(size)
            .text_color(hsla(tokens.inline_code_color));
        part = theme.refine(part, Hook::InlineCode);
    }
    if run.href.is_some() {
        part.text_style().underline = Some(UnderlineStyle {
            thickness: LINK_UNDERLINE,
            // Opaque, because GPUI 0.3 applies the opacity twice on Linux.
            color: Some(theme.colors.background.blend(hsla(tokens.link_mark_color))),
            wavy: false,
        });
        part = part.text_color(hsla(theme.source().tokens.semantic.link.default));
        part = theme.refine(part, Hook::Link);
    }
    let MarkStyle {
        mut text,
        corner_radius,
        ..
    } = mark_style(&run.look);
    if let Some(background) = text.background_color.take() {
        part = part.bg(background).rounded(corner_radius);
    }
    part.text_style().refine(&text);
    let Some(href) = run.href.clone() else {
        return part.into_any_element();
    };
    // As in links of the note: while it is written, a plain click puts the caret there.
    let is_reading = context.is_reading;
    let preview = preview.clone();
    part.cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |event, window, cx| {
            if is_reading || event.modifiers.secondary(cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        })
        .on_click(move |event, _, cx| {
            let modifiers = event.modifiers();
            let command = modifiers.secondary(cx);
            if !is_reading && !command {
                return;
            }
            let link = OpenLink {
                target: LinkTarget::Destination(href.to_string()),
                in_new_tab: command,
            };
            preview
                .update(cx, |_, cx| cx.emit(link))
                .unwrap_or_else(|error| log::debug!("the preview is gone: {error}"));
        })
        .into_any_element()
}
