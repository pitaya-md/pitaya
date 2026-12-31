use std::f32::consts::TAU;
use std::time::Duration;

use gpui::{
    AbsoluteLength, Animation, AnimationExt, App, Bounds, ElementId, Hsla, InteractiveElement,
    IntoElement, LineCap, ParentElement, PathBuilder, PathStyle, Pixels, Point, Rems, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, StrokeOptions, Styled, Window, canvas, div,
    point, px, relative, rgb,
};

use crate::control::Shades;
use crate::{ThemeContext, rems_from_px};

/// How much of something is done.
#[derive(IntoElement)]
pub struct ProgressBar {
    id: ElementId,
    label: SharedString,
    share: f32,
}

impl ProgressBar {
    /// `share` goes from 0 to 1.
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, share: f32) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            share: share.clamp(0.0, 1.0),
        }
    }
}

const BAR_HEIGHT: Rems = rems_from_px(8.0);

impl RenderOnce for ProgressBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        div()
            .id(self.id)
            .role(Role::ProgressIndicator)
            .aria_label(self.label)
            .aria_numeric_value(f64::from(self.share))
            .aria_min_numeric_value(0.0)
            .aria_max_numeric_value(1.0)
            .relative()
            .w_full()
            .h(BAR_HEIGHT)
            .rounded_full()
            .border(px(0.5))
            .border_color(colors.fill_selected)
            .bg(colors.fill_quiet)
            .child(
                div()
                    .absolute()
                    .inset(px(-0.5))
                    .right_auto()
                    .w(relative(self.share))
                    .rounded_full()
                    .bg(if window.is_window_active() {
                        Shades::new(theme, window).on(0.0)
                    } else {
                        rgb(0xaaaaaa).into()
                    }),
            )
    }
}

/// Shows that something takes a while, without saying how long.
#[derive(IntoElement)]
pub struct Spinner {
    id: ElementId,
    label: SharedString,
    size: AbsoluteLength,
}

impl Spinner {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            size: rems_from_px(16.0).into(),
        }
    }

    pub fn size(mut self, size: impl Into<AbsoluteLength>) -> Self {
        self.size = size.into();
        self
    }
}

const SPOKES: usize = 8;
const TURN: Duration = Duration::from_millis(800);
/// The spoke that is ahead, and the one behind it by a whole turn.
const OPACITIES: (f32, f32) = (0.6, 0.07);
/// How much of that is left in a window that is not active.
const INACTIVE: f32 = 0.45;

impl RenderOnce for Spinner {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let is_active = window.is_window_active();
        let color = cx.theme().colors.text;
        let color = Hsla {
            a: if is_active { 1.0 } else { INACTIVE },
            ..color
        };
        let turn = Animation::new(TURN).repeat_synced().with_steps(SPOKES);
        div()
            .id(self.id)
            .role(Role::ProgressIndicator)
            .aria_label(self.label)
            .flex_none()
            .size(self.size)
            .with_animation("turn", turn, move |spinner, progress| {
                let ahead = (progress * SPOKES as f32) as usize % SPOKES;
                spinner.child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| paint_spokes(bounds, ahead, color, window),
                    )
                    .size_full(),
                )
            })
    }
}

fn paint_spokes(bounds: Bounds<Pixels>, ahead: usize, color: Hsla, window: &mut Window) {
    let radius = bounds.size.width / 2.0;
    let width = radius * 0.25;
    let at = |angle: f32, distance: Pixels| -> Point<Pixels> {
        bounds.center() + point(distance * angle.sin(), -distance * angle.cos())
    };
    for spoke in 0..SPOKES {
        let behind = (ahead + SPOKES - spoke) % SPOKES;
        let (first, last) = OPACITIES;
        let opacity = first + (last - first) * behind as f32 / (SPOKES - 1) as f32;
        let angle = TAU * spoke as f32 / SPOKES as f32;
        let mut line = PathBuilder::stroke(width).with_style(PathStyle::Stroke(StrokeOptions {
            line_width: f32::from(width),
            line_cap: LineCap::Round,
            ..StrokeOptions::default()
        }));
        line.move_to(at(angle, radius * 0.54));
        line.line_to(at(angle, radius * 0.875));
        if let Ok(path) = line.build() {
            window.paint_path(path, color.opacity(opacity));
        }
    }
}
