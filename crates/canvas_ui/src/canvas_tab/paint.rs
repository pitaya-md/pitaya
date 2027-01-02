use gpui::{App, Background, Bounds, Hsla, PathBuilder, Pixels, Point, Window, point, px};
use json_canvas::{Arrow, Color};
use ui::{Camera, ThemeContext};

use crate::look;

const WIDTH: f32 = 2.5;
/// The length of the head of an arrow, and half of its width.
const HEAD: (f32, f32) = (13., 7.);

/// An arrow and what the file says about its look.
pub(super) struct Line {
    pub arrow: Arrow,
    pub color: Option<Color>,
    pub has_start: bool,
    pub has_end: bool,
    pub is_selected: bool,
}

pub(super) fn paint_lines(
    lines: &[Line],
    camera: Camera,
    view: Bounds<Pixels>,
    window: &mut Window,
    cx: &App,
) {
    let plain = cx.theme().colors.text_muted;
    let scale = (camera.zoom as f32).clamp(0.3, 2.);
    for line in lines {
        let color = match line.is_selected {
            true => cx.theme().colors.accent,
            false => look::color(line.color).unwrap_or(plain),
        };
        let place = |place| view.origin + camera.shown(place);
        let [one, two] = line.arrow.controls.map(place);
        let (mut from, mut to) = (place(line.arrow.from), place(line.arrow.to));
        // The line ends inside of the head, whose tip is thinner than it.
        if line.has_start {
            from = paint_head(from, one, scale, color, window);
        }
        if line.has_end {
            to = paint_head(to, two, scale, color, window);
        }
        let mut path = PathBuilder::stroke(px((WIDTH * scale).max(1.)));
        path.move_to(from);
        path.cubic_bezier_to(to, one, two);
        paint(path, color, window);
    }
}

/// Gives the back of the head, where the line ends.
fn paint_head(
    tip: Point<Pixels>,
    from: Point<Pixels>,
    scale: f32,
    color: Hsla,
    window: &mut Window,
) -> Point<Pixels> {
    let by = tip - from;
    let length = by.magnitude() as f32;
    if length == 0. {
        return tip;
    }
    let along = by / length;
    let across = point(-along.y, along.x);
    let back = tip - along * (HEAD.0 * scale);
    let side = across * (HEAD.1 * scale);
    let mut path = PathBuilder::fill();
    path.add_polygon(&[tip, back + side, back - side], true);
    paint(path, color, window);
    back
}

fn paint(path: PathBuilder, color: Hsla, window: &mut Window) {
    match path.build() {
        Ok(path) => window.paint_path(path, Background::from(color)),
        Err(error) => log::debug!("an arrow cannot be drawn: {error}"),
    }
}
