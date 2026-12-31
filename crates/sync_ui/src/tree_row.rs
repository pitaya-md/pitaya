use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Toggled, Window, div, prelude::FluentBuilder,
};
use ui::{Checkbox, Icon, IconName, Label, LabelSize, ThemeContext, Tone, rems_from_px};

const INDENT: f32 = 16.;

/// A line of a tree in which a person marks folders and files.
pub struct TreeRow {
    pub id: String,
    pub label: SharedString,
    pub icon: IconName,
    pub state: Toggled,
    /// Something else decides about it.
    pub is_locked: bool,
    pub depth: usize,
    /// What opens a folder, or the place for it.
    pub arrow: Option<Div>,
    pub end: Option<SharedString>,
}

impl TreeRow {
    pub const HEIGHT: f32 = 28.;
    pub const ARROW: f32 = 20.;

    pub fn draw(self, toggle: impl Fn(&mut Window, &mut App) + 'static, cx: &App) -> AnyElement {
        let theme = cx.theme();
        let hover = theme.colors.fill_quiet;
        let is_locked = self.is_locked;
        let press = Rc::new(toggle);
        let check = {
            let press = Rc::clone(&press);
            Checkbox::new(format!("{}-box", self.id), self.label.clone(), self.state)
                .hide_label()
                .disabled(is_locked)
                .on_toggle(move |_, window, cx| {
                    cx.stop_propagation();
                    press(window, cx);
                })
        };
        let id = self.id;
        let start = div()
            .id(format!("{id}-row"))
            .debug_selector(move || id)
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(rems_from_px(8.))
            .when(!is_locked, |start| {
                start.on_click(move |_, window, cx| press(window, cx))
            })
            .child(check)
            .child(Icon::new(self.icon).color(theme.colors.text_secondary))
            .child(div().flex_1().min_w_0().child(Label::new(self.label)));
        let end = self.end.map(|end| {
            let end = Label::new(end).size(LabelSize::Small).tone(Tone::Muted);
            div().flex_none().max_w(rems_from_px(150.)).child(end)
        });
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(4.))
            .w_full()
            .h(rems_from_px(Self::HEIGHT))
            .pl(rems_from_px(8. + INDENT * self.depth as f32))
            .pr(rems_from_px(10.))
            .when(!is_locked, |row| row.hover(move |row| row.bg(hover)))
            .children(self.arrow)
            .child(start)
            .children(end)
            .into_any_element()
    }
}
