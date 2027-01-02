use gpui::{Div, IntoElement, ParentElement, Styled, div};

use crate::rems_from_px;

/// The buttons that end a dialog, the one that goes on last. Those that do not fit go to another
/// line, because the words of some languages are longer.
pub fn dialog_buttons() -> Div {
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .max_w_full()
        .items_center()
        .justify_end()
        .gap(rems_from_px(8.))
}

/// The end of a dialog, with something apart at the start. When there is no room for both, the
/// buttons go below it.
pub fn dialog_footer(start: Option<impl IntoElement>, buttons: Div) -> Div {
    let start = start.map(|start| div().flex().flex_auto().min_w_0().child(start));
    dialog_buttons().children(start).child(buttons)
}
