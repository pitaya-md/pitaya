//! The parts of a dialog about sync or sharing.

use gpui::{
    AnyElement, App, Context, DismissEvent, Div, EventEmitter, InteractiveElement, ParentElement,
    Role, SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use settings_ui::DialogHeader;
use ui::{Button, ButtonVariant, Label, LabelSize, ThemeContext, Tone, rems_from_px};

use crate::choice_row::row_height;

/// How wide a dialog with a list is.
pub const WIDTH: f32 = 420.;

/// The first line of a dialog, with the button that closes it.
pub fn header<V: EventEmitter<DismissEvent>>(
    title: impl Into<SharedString>,
    cx: &Context<V>,
) -> DialogHeader {
    let this = cx.weak_entity();
    DialogHeader::new(title, move |_, cx| {
        this.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
    })
}

/// The content of a dialog, one part below the other.
pub fn body(width: f32) -> Div {
    div()
        .w(rems_from_px(width))
        .max_w_full()
        .px(rems_from_px(22.))
        .pt(rems_from_px(14.))
        .pb(rems_from_px(20.))
        .flex()
        .flex_col()
        .gap(rems_from_px(16.))
}

/// A button beside the one that does what the dialog is for.
pub fn quiet_button(
    id: &'static str,
    label: impl Into<SharedString>,
    is_disabled: bool,
    press: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    let button = Button::new(id, label)
        .variant(ButtonVariant::Ghost)
        .disabled(is_disabled)
        .on_click(move |_, window, cx| press(window, cx));
    div().debug_selector(|| id.to_owned()).child(button)
}

/// The buttons that end a dialog. The last one goes on.
pub fn buttons(buttons: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .justify_end()
        .gap(rems_from_px(8.))
        .children(buttons)
}

/// Small text that explains a dialog.
pub fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_size(theme.metrics.font_size - px(1.))
        .text_color(Tone::Secondary.color(theme))
        .child(text.into())
}

/// What went wrong.
pub fn problem(text: SharedString, cx: &App) -> Stateful<Div> {
    div()
        .id("problem")
        .role(Role::Alert)
        .debug_selector({
            let text = text.clone();
            move || format!("problem: {text}")
        })
        .aria_label(text.clone())
        .text_color(Tone::Error.color(cx.theme()))
        .child(text)
}

/// Something that a press does to a view.
pub fn press<V: 'static>(
    cx: &Context<V>,
    act: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let this = cx.weak_entity();
    move |window, cx| {
        this.update(cx, |this, cx| act(this, window, cx)).ok();
    }
}

/// The buttons that end a dialog, with one apart at the start.
pub fn footer(start: Option<Div>, end: impl IntoIterator<Item = Div>) -> Div {
    div()
        .flex()
        .children(start)
        .child(div().flex_1())
        .child(buttons(end))
}

/// The name of a part of a dialog.
pub fn part_title(text: impl Into<SharedString>) -> Label {
    Label::new(text)
        .size(LabelSize::Small)
        .tone(Tone::Secondary)
}

/// A box around rows, as high as they are, up to a height from which on they scroll.
pub fn rows(id: &'static str, rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    const MOST_ROWS: f32 = 6.5;
    let height = row_height(cx) * MOST_ROWS;
    let colors = &cx.theme().colors;
    let rows: Vec<_> = rows.into_iter().collect();
    let is_long = rows.len() as f32 > MOST_ROWS;
    div()
        .rounded(rems_from_px(8.))
        .border_1()
        .border_color(colors.settings_group_border)
        .bg(colors.settings_group)
        .overflow_hidden()
        .child(
            div()
                .id(id)
                .py(rems_from_px(3.))
                .when(is_long, |list| list.max_h(height).overflow_y_scroll())
                .children(rows),
        )
}
