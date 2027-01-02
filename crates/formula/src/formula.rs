//! Formulas as shapes, so that the note, the reading view, HTML and PDF all draw the same one.

mod draw;
mod fonts;
mod svg;

use css::Color;
use language::tr;

pub use draw::{Allowance, draw};
pub use fonts::plain_font;
pub use svg::BLEED;

language::translations!();

/// Where a formula is, which decides how much room it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Display {
    /// Between words.
    Inline,
    /// On its own.
    Block,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FormulaError {
    #[error("{0}")]
    Syntax(String),
    #[error("{}", tr!("the formula is too large"))]
    TooLarge,
    #[error("{}", tr!("the formula shows nothing"))]
    Empty,
    #[error("{}", tr!("no font has the character {character:?}", character = .0))]
    Character(char),
    #[error("{}", tr!("the formula could not be drawn"))]
    Failed,
}

/// A drawn formula. All lengths are in ems of the text around it, and `y` grows downwards from the
/// baseline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Formula {
    pub width: f64,
    /// How far it goes above the baseline.
    pub ascent: f64,
    /// How far it goes below the baseline.
    pub descent: f64,
    pub shapes: Vec<Shape>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shape {
    pub path: Vec<Segment>,
    pub paint: Paint,
    /// Set when the formula asks for a color. Others take that of the text.
    pub color: Option<Color>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint {
    Fill,
    /// A line of this width.
    Stroke(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move([f64; 2]),
    Line([f64; 2]),
    Quadratic([f64; 2], [f64; 2]),
    Cubic([f64; 2], [f64; 2], [f64; 2]),
    Close,
}

impl Formula {
    pub fn height(&self) -> f64 {
        self.ascent + self.descent
    }
}
