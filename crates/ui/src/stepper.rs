use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui::{
    App, ElementId, InteractiveElement, IntoElement, ParentElement, Rems, RenderOnce, Role,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use language::tr;

use crate::control::{control_focus, focus_ring, pressed};
use crate::{
    Icon, IconName, IconSize, SelectNext, SelectPrevious, ThemeContext, actions, rems_from_px,
};

type ChangeHandler = Rc<dyn Fn(f64, &mut Window, &mut App)>;

/// Two arrows that make a number larger or smaller. Something next to them shows the number.
#[derive(IntoElement)]
pub struct Stepper {
    id: ElementId,
    label: SharedString,
    value: f64,
    range: RangeInclusive<f64>,
    step: f64,
    is_disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Stepper {
    pub fn new(
        id: impl Into<ElementId>,
        label: impl Into<SharedString>,
        value: f64,
        range: RangeInclusive<f64>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            value,
            range,
            step: 1.0,
            is_disabled: false,
            on_change: None,
        }
    }

    pub fn step(mut self, step: f64) -> Self {
        self.step = step;
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    pub fn on_change(mut self, handler: impl Fn(f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

const HEIGHT: Rems = rems_from_px(24.0);
const DISABLED: f32 = 0.5;

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = control_focus(&self.id, window, cx);
        let theme = cx.theme();
        let radius = theme.metrics.scaled(px(6.0));
        let colors = &theme.colors;
        let (fill, text) = if self.is_disabled {
            (
                colors.surface_raised.opacity(DISABLED),
                colors.text_disabled,
            )
        } else {
            let text = if window.is_window_active() {
                colors.text
            } else {
                colors.text_muted
            };
            (colors.surface_raised, text)
        };
        let (value, range) = (self.value, self.range.clone());
        let on_change = self.on_change.filter(|_| !self.is_disabled);
        let move_by = on_change.map(|on_change| {
            let step = self.step;
            Rc::new(move |steps: f64, window: &mut Window, cx: &mut App| {
                let new = (value + steps * step).clamp(*range.start(), *range.end());
                if new != value {
                    on_change(new, window, cx);
                }
            })
        });
        let half = |icon, label: &'static str, steps: f64| {
            let when_pressed = pressed(fill, theme);
            div()
                .id(label)
                .flex_none()
                .h(HEIGHT * 0.5)
                .w_full()
                .flex()
                .items_center()
                .justify_center()
                .role(Role::Button)
                .aria_label(label)
                .child(Icon::new(icon).size(IconSize::Small))
                .when_some(move_by.clone(), |half, move_by| {
                    half.active(move |style| style.bg(when_pressed))
                        .on_click(move |_, window, cx| move_by(steps, window, cx))
                })
        };
        let control = div()
            .id(self.id)
            .key_context(actions::SLIDER)
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .w(rems_from_px(20.0))
            .h(HEIGHT)
            .rounded(radius)
            .bg(fill)
            .text_color(text)
            .role(Role::SpinButton)
            .aria_label(self.label)
            .aria_numeric_value(self.value)
            .aria_min_numeric_value(*self.range.start())
            .aria_max_numeric_value(*self.range.end())
            .aria_numeric_value_step(self.step)
            .child(half(IconName::ChevronUp, tr!("Increase").as_str(), 1.0).rounded_t(radius))
            .child(
                div()
                    .absolute()
                    .top(rems_from_px(11.5))
                    .w(rems_from_px(14.0))
                    .h(px(1.0))
                    .bg(colors.border_strong),
            )
            .child(half(IconName::ChevronDown, tr!("Decrease").as_str(), -1.0).rounded_b(radius));
        let Some(move_by) = move_by else {
            return control;
        };
        let (forwards, increment, decrement) = (move_by.clone(), move_by.clone(), move_by.clone());
        control
            .track_focus(&focus)
            .children(focus_ring(&focus, radius, theme, window))
            .on_action(move |_: &SelectNext, window, cx| forwards(1.0, window, cx))
            .on_action(move |_: &SelectPrevious, window, cx| move_by(-1.0, window, cx))
            .on_a11y_action(gpui::accesskit::Action::Increment, move |_, window, cx| {
                increment(1.0, window, cx);
            })
            .on_a11y_action(gpui::accesskit::Action::Decrement, move |_, window, cx| {
                decrement(-1.0, window, cx);
            })
    }
}
