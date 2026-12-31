use std::{cell::Cell, collections::HashMap, sync::Arc, thread};

use css::Color;
use ratex_layout::{LayoutOptions, layout_with_fallback_metrics, to_display_list, validate_layout};
use ratex_types::{
    color::Color as Tint, display_item::DisplayItem, math_style::MathStyle,
    path_command::PathCommand,
};

use crate::{Display, Formula, FormulaError, Paint, Segment, Shape, fonts};

/// Longer ones take too long to draw while someone types.
const MOST_BYTES: usize = 10_000;
/// In ems. A short formula can ask for any size.
const LONGEST_SIDE: f64 = 2_000.;
/// A short formula can ask for lines with any number of dashes.
const MOST_SEGMENTS: usize = 100_000;
/// Enough for a book with thousands of formulas.
const MOST_SEGMENTS_IN_ALL: usize = 20 * MOST_SEGMENTS;
/// Nested formulas are read by functions that call themselves, which the small stacks of the system's
/// worker threads have no room for.
const STACK: usize = 8 * 1024 * 1024;
const STROKE: f64 = 0.0375;
/// How long a dash and the gap after it are, for the thickness of the line.
const DASH: f64 = 3.;
/// Stands for the color of the text, because no formula can ask for it.
const TEXT_TINT: Tint = Tint {
    r: -1.,
    g: -1.,
    b: -1.,
    a: 1.,
};

/// How much the formulas of one document can still take, so that many large ones do not take all
/// memory together.
#[derive(Debug)]
pub struct Allowance {
    segments: Cell<usize>,
}

impl Default for Allowance {
    fn default() -> Self {
        Self {
            segments: Cell::new(MOST_SEGMENTS_IN_ALL),
        }
    }
}

impl Allowance {
    /// Draws like [`draw`], until the formulas are too large together.
    pub fn draw(&self, source: &str, display: Display) -> Result<Formula, FormulaError> {
        let left = self.segments.get();
        if left == 0 {
            return Err(FormulaError::TooLarge);
        }
        let result = draw(source, display);
        let used = match &result {
            Ok(formula) => count(&formula.shapes),
            Err(FormulaError::TooLarge) => MOST_SEGMENTS,
            Err(_) => 0,
        };
        self.segments.set(left.saturating_sub(used));
        result
    }
}

/// Draws a formula written in TeX, with the commands that KaTeX knows.
pub fn draw(source: &str, display: Display) -> Result<Formula, FormulaError> {
    if source.len() > MOST_BYTES {
        return Err(FormulaError::TooLarge);
    }
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .name("formula".into())
            .stack_size(STACK)
            .spawn_scoped(scope, || lay_out(source, display));
        // A panic ends only the thread.
        let drawn = worker.ok().and_then(|worker| worker.join().ok());
        drawn.unwrap_or(Err(FormulaError::Failed))
    })
}

fn lay_out(source: &str, display: Display) -> Result<Formula, FormulaError> {
    let nodes = ratex_parser::parse(source.trim())
        .map_err(|error| FormulaError::Syntax(error.to_string()))?;
    let options = LayoutOptions::default()
        .with_style(match display {
            Display::Inline => MathStyle::Text,
            Display::Block => MathStyle::Display,
        })
        .with_color(TEXT_TINT);
    let metrics = source
        .chars()
        .filter_map(|character| Some((character, fonts::fallback_metrics(character)?)));
    let metrics: HashMap<_, _> = metrics.collect();
    let layout = layout_with_fallback_metrics(&nodes, &options, Arc::new(metrics));
    validate_layout(&layout).map_err(|_| FormulaError::TooLarge)?;
    let list = to_display_list(&layout);

    let mut formula = Formula {
        width: list.width,
        ascent: list.height,
        descent: list.depth,
        shapes: Vec::with_capacity(list.items.len()),
    };
    if !(formula.width > 0. && formula.height() > 0.) {
        return Err(FormulaError::Empty);
    }
    if formula.width > LONGEST_SIDE || formula.height() > LONGEST_SIDE {
        return Err(FormulaError::TooLarge);
    }
    let mut segments = 0;
    for item in list.items {
        let drawn = formula.shapes.len();
        push(item, list.height, &mut formula.shapes)?;
        segments += count(&formula.shapes[drawn..]);
        if segments > MOST_SEGMENTS {
            return Err(FormulaError::TooLarge);
        }
    }
    Ok(formula)
}

fn count(shapes: &[Shape]) -> usize {
    shapes.iter().map(|shape| shape.path.len()).sum()
}

/// Adds what an item looks like. Items count `y` from the top of the formula.
fn push(item: DisplayItem, baseline: f64, shapes: &mut Vec<Shape>) -> Result<(), FormulaError> {
    match item {
        DisplayItem::GlyphPath {
            x,
            y,
            scale,
            font,
            char_code,
            color,
        } => {
            let path = fonts::outline(&font, char_code, [x, y - baseline], scale)?;
            if !path.is_empty() {
                shapes.push(fill(path, color));
            }
        }
        DisplayItem::Line {
            x,
            y,
            width,
            thickness,
            color,
            dashed,
        } => {
            let top = y - baseline - thickness / 2.;
            if !dashed {
                shapes.push(fill(rectangle([x, top], [width, thickness]), color));
                return Ok(());
            }
            let step = 2. * DASH * thickness;
            let count = (width / step).ceil() as usize;
            if count > MOST_SEGMENTS {
                return Err(FormulaError::TooLarge);
            }
            let dashes = (0..count).flat_map(|index| {
                let start = index as f64 * step;
                let length = (DASH * thickness).min(width - start);
                rectangle([x + start, top], [length, thickness])
            });
            shapes.push(fill(dashes.collect::<Vec<_>>(), color));
        }
        DisplayItem::Rect {
            x,
            y,
            width,
            height,
            color,
        } => shapes.push(fill(rectangle([x, y - baseline], [width, height]), color)),
        DisplayItem::Path {
            x,
            y,
            commands,
            fill: is_filled,
            color,
        } => {
            let at = |dx: f64, dy: f64| [x + dx, y - baseline + dy];
            let segments = commands.iter().map(|command| match *command {
                PathCommand::MoveTo { x, y } => Segment::Move(at(x, y)),
                PathCommand::LineTo { x, y } => Segment::Line(at(x, y)),
                PathCommand::QuadTo { x1, y1, x, y } => Segment::Quadratic(at(x1, y1), at(x, y)),
                PathCommand::CubicTo {
                    x1,
                    y1,
                    x2,
                    y2,
                    x,
                    y,
                } => Segment::Cubic(at(x1, y1), at(x2, y2), at(x, y)),
                PathCommand::Close => Segment::Close,
            });
            let segments: Vec<_> = segments.collect();
            if !is_filled {
                shapes.push(Shape {
                    path: segments,
                    paint: Paint::Stroke(STROKE),
                    color: own_color(color),
                });
                return Ok(());
            }
            // Parts that overlap would cut holes into each other in one shape.
            let parts = segments.chunk_by(|_, next| !matches!(next, Segment::Move(_)));
            shapes.extend(parts.map(|part| fill(part, color)));
        }
    }
    Ok(())
}

fn fill(path: impl Into<Vec<Segment>>, color: Tint) -> Shape {
    Shape {
        path: path.into(),
        paint: Paint::Fill,
        color: own_color(color),
    }
}

fn own_color(tint: Tint) -> Option<Color> {
    (tint != TEXT_TINT).then_some(Color {
        red: tint.r,
        green: tint.g,
        blue: tint.b,
        alpha: tint.a,
    })
}

fn rectangle([left, top]: [f64; 2], [width, height]: [f64; 2]) -> [Segment; 5] {
    let (right, bottom) = (left + width, top + height);
    [
        Segment::Move([left, top]),
        Segment::Line([right, top]),
        Segment::Line([right, bottom]),
        Segment::Line([left, bottom]),
        Segment::Close,
    ]
}
