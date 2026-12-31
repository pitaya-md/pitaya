use std::cell::Cell;
use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui::{
    App, Bounds, Div, ElementId, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, RenderOnce, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, canvas, div, prelude::FluentBuilder, px, relative,
    size,
};

use theme::Hook;

use crate::control::{Shades, control_focus, focus_ring};
use crate::toggle::thumb;
use crate::{SelectNext, SelectPrevious, ThemeContext, actions};

type ChangeHandler = Rc<dyn Fn(f64, &mut Window, &mut App)>;

/// Picks a number by feel. It is as wide as its parent lets it be.
#[derive(IntoElement)]
pub struct Slider {
    id: ElementId,
    label: SharedString,
    value: f64,
    range: RangeInclusive<f64>,
    step: Option<f64>,
    is_disabled: bool,
    on_change: Option<ChangeHandler>,
}

impl Slider {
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
            step: None,
            is_disabled: false,
            on_change: None,
        }
    }

    /// Only lets the user pick multiples of `step` from the start of the range.
    pub fn step(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    pub fn disabled(mut self, is_disabled: bool) -> Self {
        self.is_disabled = is_disabled;
        self
    }

    /// Called with each value that the user drags or steps over.
    pub fn on_change(mut self, handler: impl Fn(f64, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

/// The nearest value that the user may pick.
fn nearest(value: f64, range: &RangeInclusive<f64>, step: Option<f64>) -> f64 {
    let (start, end) = (*range.start(), *range.end());
    let value = match step {
        Some(step) => start + ((value - start) / step).round() * step,
        None => value,
    };
    value.clamp(start, end)
}

fn value_at(
    x: Pixels,
    track: Bounds<Pixels>,
    thumb_width: Pixels,
    range: &RangeInclusive<f64>,
    step: Option<f64>,
) -> f64 {
    let travel = track.size.width - thumb_width;
    let share = f64::from((x - track.left() - thumb_width / 2.0) / travel).clamp(0.0, 1.0);
    let value = range.start() + share * (range.end() - range.start());
    nearest(value, range, step)
}

/// Pointing anywhere at a slider shows on all of it.
const GROUP: &str = "slider";
const THUMB_WIDTH: Pixels = px(20.0);
const HEIGHT: Pixels = px(16.0);
const TRACK_HEIGHT: Pixels = px(6.0);
/// What an arrow key moves by when the slider has no step.
const KEYBOARD_STEPS: f64 = 10.0;

#[derive(Default)]
struct Drag {
    track: Rc<Cell<Bounds<Pixels>>>,
    is_active: Rc<Cell<bool>>,
}

impl RenderOnce for Slider {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = control_focus(&self.id, window, cx);
        let drag = window.use_keyed_state((self.id.clone(), "drag"), cx, |_, _| Drag::default());
        let Drag { track, is_active } = drag.read(cx);
        let (bounds, is_dragged) = (track.clone(), is_active.clone());
        let theme = cx.theme();
        let [thumb_width, height, track_height] =
            [THUMB_WIDTH, HEIGHT, TRACK_HEIGHT].map(|size| theme.metrics.scaled(size));
        let length = self.range.end() - self.range.start();
        let share = if length > 0.0 {
            ((self.value - self.range.start()) / length).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let track_color = theme.colors.fill_quiet_strong;
        let fill = if self.is_disabled {
            track_color
        } else {
            Shades::new(theme, window).on(0.14)
        };
        let line = |color| {
            div()
                .absolute()
                .top((height - track_height) / 2.0)
                .left_0()
                .h(track_height)
                .rounded_full()
                .bg(color)
        };
        let can_change = !self.is_disabled;
        let themed = |part: Div, hook| {
            let hover = theme.hook(hook).filter(|_| can_change);
            let part = theme.refine(part, hook);
            part.when_some(hover, |part, refinement| {
                part.group_hover(GROUP, |_| refinement.hover.clone())
            })
        };
        let range = themed(line(fill), Hook::SliderRange);
        let slider = div()
            .id(self.id)
            .key_context(actions::SLIDER)
            .group(GROUP)
            .relative()
            .w_full()
            .h(height)
            .role(Role::Slider)
            .aria_label(self.label)
            .aria_numeric_value(self.value)
            .aria_min_numeric_value(*self.range.start())
            .aria_max_numeric_value(*self.range.end())
            .child(themed(line(track_color), Hook::SliderTrack).right_0())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right(thumb_width)
                    .h_full()
                    .child(range.w(relative(share)).pr(thumb_width / 2.0))
                    .child(
                        themed(thumb(size(thumb_width, height)), Hook::SliderThumb)
                            .absolute()
                            .top_0()
                            .left(relative(share))
                            .children(focus_ring(&focus, height / 2.0, theme, window)),
                    ),
            );
        let Some(on_change) = self.on_change.filter(|_| !self.is_disabled) else {
            return slider;
        };
        let (value, range, step) = (self.value, self.range, self.step);
        let key_step = step.unwrap_or(length / KEYBOARD_STEPS);
        let change = Rc::new(move |new: f64, window: &mut Window, cx: &mut App| {
            if new != value {
                on_change(new, window, cx);
            }
        });
        let move_to = {
            let (change, bounds, range) = (change.clone(), bounds.clone(), range.clone());
            Rc::new(move |x: Pixels, window: &mut Window, cx: &mut App| {
                change(
                    value_at(x, bounds.get(), thumb_width, &range, step),
                    window,
                    cx,
                );
            })
        };
        let move_by = move |steps: f64, window: &mut Window, cx: &mut App| {
            change(nearest(value + steps * key_step, &range, step), window, cx);
        };
        let move_by = Rc::new(move_by);
        let (forwards, increment, decrement) = (move_by.clone(), move_by.clone(), move_by.clone());
        slider
            .track_focus(&focus)
            .aria_numeric_value_step(key_step)
            .on_action(move |_: &SelectNext, window, cx| forwards(1.0, window, cx))
            .on_action(move |_: &SelectPrevious, window, cx| move_by(-1.0, window, cx))
            .on_a11y_action(gpui::accesskit::Action::Increment, move |_, window, cx| {
                increment(1.0, window, cx);
            })
            .on_a11y_action(gpui::accesskit::Action::Decrement, move |_, window, cx| {
                decrement(-1.0, window, cx);
            })
            .on_mouse_down(MouseButton::Left, {
                let (is_dragged, move_to) = (is_dragged.clone(), move_to.clone());
                move |event: &MouseDownEvent, window, cx| {
                    is_dragged.set(true);
                    move_to(event.position.x, window, cx);
                }
            })
            .child(
                canvas(
                    move |area, _, _| bounds.set(area),
                    move |_, (), window, _| {
                        let is_moving = is_dragged.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.capture() && is_moving.get() {
                                move_to(event.position.x, window, cx);
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, phase, _, _| {
                            if phase.capture() {
                                is_dragged.set(false);
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}
