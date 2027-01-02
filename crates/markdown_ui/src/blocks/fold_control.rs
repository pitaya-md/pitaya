use gpui::{
    AnyElement, App, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Role,
    StatefulInteractiveElement, Styled, div,
};
use language::tr;
use ui::{Icon, IconName};

/// How large the arrow is, relative to the text.
const SCALE: f32 = 0.9;

/// The arrow in the margin beside a line that can be folded. `line` tells it from the others.
pub(crate) fn fold_control(
    line: usize,
    is_folded: bool,
    size: Pixels,
    color: Hsla,
    toggle: impl Fn(&mut App) + 'static,
) -> AnyElement {
    let (icon, label) = if is_folded {
        (IconName::DisclosureRight, tr!("Unfold"))
    } else {
        (IconName::DisclosureDown, tr!("Fold"))
    };
    div()
        .id(("fold-control", line))
        .role(Role::Button)
        .aria_label(label)
        .aria_expanded(!is_folded)
        .size(size)
        .flex()
        .items_center()
        .justify_center()
        .cursor_default()
        .block_mouse_except_scroll()
        .opacity(0.8)
        .hover(|control| control.opacity(1.))
        .on_click(move |_, _, cx| toggle(cx))
        .child(Icon::new(icon).size(size * SCALE).color(color))
        .into_any_element()
}
