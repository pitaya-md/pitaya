use crate::live_preview::KeptSides;
use gpui::{App, InteractiveElement, IntoElement, ParentElement, Pixels, Styled, div, px};
use markdown::ConflictSide;
use std::rc::Rc;
use ui::{Button, ButtonVariant, ControlSize};

pub(crate) fn conflict_side_name(side: ConflictSide) -> &'static str {
    match side {
        ConflictSide::Local => "This Computer",
        ConflictSide::Remote => "Other Device",
    }
}

/// The buttons at the right end of the title of a version. They take no space from the text.
pub(crate) fn conflict_buttons(
    side: ConflictSide,
    width: Pixels,
    height: Pixels,
    keep: impl Fn(KeptSides, &mut App) + 'static,
) -> impl IntoElement {
    let keep = Rc::new(keep);
    let button = |id: &'static str, label: &'static str, kept: KeptSides| {
        let keep = keep.clone();
        let button = Button::new(id, label)
            .size(ControlSize::Small)
            .variant(ButtonVariant::Ghost)
            .on_click(move |_, _, cx| keep(kept, cx));
        div()
            .debug_selector(move || format!("{id} {side:?}"))
            .child(button)
    };
    let both =
        (side == ConflictSide::Local).then(|| button("keep-both", "Keep Both", KeptSides::Both));
    let buttons = div()
        .absolute()
        .right(px(0.))
        .h(height)
        .flex()
        .items_center()
        .gap(px(4.))
        .children(both)
        .child(button("keep-this", "Keep This", KeptSides::One(side)));
    div()
        .relative()
        .w(px(0.))
        .h(height)
        .child(div().absolute().w(width).h(height).child(buttons))
}
