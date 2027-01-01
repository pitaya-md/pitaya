use crate::style::MarkdownStyle;
use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, Refineable, SharedString,
    StatefulInteractiveElement, Styled, Window, div,
};
use note_text::CalloutKind;
use ui::{Icon, IconName, IconShape};

/// The icon at the start of a callout's title, and the title itself when the note has none.
pub(crate) fn callout_icon(
    kind: &CalloutKind,
    label: Option<SharedString>,
    style: &MarkdownStyle,
) -> impl IntoElement + use<> {
    let callout = style.callout(kind);
    let shape = callout.icon.clone();
    let shape = shape.unwrap_or(IconShape::Named(kind.icon()));
    let size = style.parts.icon_size;
    let gap = size / 2.;
    let selector = format!("callout-{}", label.as_deref().unwrap_or_default());
    let mut icon_and_label = div();
    icon_and_label.text_style().refine(&callout.title.text);
    icon_and_label
        .debug_selector(move || selector)
        .flex()
        .items_center()
        .gap(gap)
        .pr(gap)
        .child(shape.draw(size, callout.color))
        .children(label)
}

pub(crate) fn fold_button(
    kind: &CalloutKind,
    is_collapsed: bool,
    style: &MarkdownStyle,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let chevron = if is_collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    let size = style.parts.icon_size;
    div()
        .id("fold")
        .ml(size / 2.)
        .cursor_pointer()
        .block_mouse_except_scroll()
        .on_click(on_click)
        .child(
            Icon::new(chevron)
                .size(size)
                .color(style.callout(kind).color),
        )
}
