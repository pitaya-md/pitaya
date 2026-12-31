use crate::style::CheckboxStyle;
use gpui::{
    App, ClickEvent, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, Toggled, Window, div, prelude::FluentBuilder,
};
use ui::{IconName, IconShape};

pub(crate) fn checkbox<F: Fn(&ClickEvent, &mut Window, &mut App) + 'static>(
    is_checked: bool,
    task: Option<String>,
    style: &CheckboxStyle,
    on_click: F,
) -> impl IntoElement + use<F> {
    let look = if is_checked {
        &style.done
    } else {
        &style.to_do
    };
    let shape = look.icon.clone();
    let shape = shape.or(is_checked.then_some(IconShape::Named(IconName::Check)));
    div()
        .id("checkbox")
        .role(Role::CheckBox)
        .aria_toggled(if is_checked {
            Toggled::True
        } else {
            Toggled::False
        })
        .when_some(task, |checkbox, task| {
            checkbox.aria_label(task.trim().to_owned())
        })
        .size(style.size)
        .rounded(look.radius)
        .bg(look.fill)
        .border(look.border_width)
        .border_color(look.border)
        .flex()
        .items_center()
        .justify_center()
        .cursor_default()
        .block_mouse_except_scroll()
        .on_click(on_click)
        .when_some(look.hover, |checkbox, (fill, border)| {
            checkbox.hover(|style| style.bg(fill).border_color(border))
        })
        .children(shape.map(|shape| shape.draw(style.size * 0.8, look.mark)))
}
