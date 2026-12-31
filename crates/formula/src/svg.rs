use std::fmt::Write;

use css::Color;

use crate::{Formula, Paint, Segment};

/// Enough for a tenth of a pixel at any size a formula shows in.
const UNITS: f64 = 1000.;

/// In ems. Round letters go a little past the sides of a formula, where a picture would cut them.
pub const BLEED: f64 = 0.125;

impl Formula {
    /// An SVG that needs nothing else, for text of `size` pixels. It has [`BLEED`] on each side.
    pub fn svg(&self, size: f64, color: Color) -> String {
        let [red, green, blue, _] = color.to_rgba8();
        let (width, height) = (
            (self.width + 2. * BLEED) * size,
            (self.height() + 2. * BLEED) * size,
        );
        self.element(
            BLEED,
            &format!(
                "width=\"{width}\" height=\"{height}\" color=\"rgb({red},{green},{blue})\" \
             opacity=\"{}\"",
                color.alpha.clamp(0., 1.)
            ),
        )
    }

    /// An SVG inside a page of HTML. It follows the size and the color of the text around it.
    pub fn html(&self) -> String {
        self.element(0., &format!(
            "aria-hidden=\"true\" style=\"overflow:visible;width:{:.3}em;vertical-align:{:.3}em\"",
            self.width, -self.descent
        ))
    }

    /// The shapes alone, for the middle of another SVG. One unit is an em of the text around it, and
    /// they start on its baseline.
    pub fn shapes(&self) -> String {
        format!(
            "<g transform=\"scale({})\">{}</g>",
            1. / UNITS,
            self.paths()
        )
    }

    fn element(&self, bleed: f64, attributes: &str) -> String {
        let mut svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{} {} {} {}\" {attributes}>",
            units(-bleed),
            units(-self.ascent - bleed),
            units(self.width + 2. * bleed),
            units(self.height() + 2. * bleed)
        );
        svg.push_str(&self.paths());
        svg.push_str("</svg>");
        svg
    }

    fn paths(&self) -> String {
        let mut svg = String::new();
        for shape in &self.shapes {
            let color = match shape.color {
                None => "currentColor".to_owned(),
                Some(color) => color.to_string(),
            };
            let paint = match shape.paint {
                Paint::Fill => format!("fill=\"{color}\""),
                Paint::Stroke(width) => {
                    format!(
                        "fill=\"none\" stroke=\"{color}\" stroke-width=\"{}\"",
                        units(width)
                    )
                }
            };
            let path = path(&shape.path);
            svg.extend(["<path ", &paint, " d=\"", &path, "\"/>"]);
        }
        svg
    }
}

fn units(length: f64) -> i64 {
    (length * UNITS).round() as i64
}

fn path(segments: &[Segment]) -> String {
    let mut path = String::new();
    let mut write = |letter: char, points: &[[f64; 2]]| {
        path.push(letter);
        for (index, [x, y]) in points.iter().enumerate() {
            let space = if index == 0 { "" } else { " " };
            let _ = write!(path, "{space}{} {}", units(*x), units(*y));
        }
    };
    for segment in segments {
        match *segment {
            Segment::Move(to) => write('M', &[to]),
            Segment::Line(to) => write('L', &[to]),
            Segment::Quadratic(control, to) => write('Q', &[control, to]),
            Segment::Cubic(first, second, to) => write('C', &[first, second, to]),
            Segment::Close => write('Z', &[]),
        }
    }
    path
}
