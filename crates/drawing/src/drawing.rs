//! Reads the drawings that notes keep in code blocks, turns them into SVG, and changes them.
//!
//! A drawing is one JSON document in a block with the language [`LANGUAGE`]. Its scene is an
//! Excalidraw file of version 2, which the other apps edit with Excalidraw itself.

mod arrange;
mod change;
mod crop;
mod elbow;
mod outline;
mod parts;
mod pen;
mod picture;
mod scene;
mod shapes;
mod sheet;
mod svg;

pub use arrange::{Axis, Edge, NotPasted, Order, Place};
pub use change::{ArrowKind, Figure, Font, FontKind, Style, StyleChange, TextAt, new_drawing};
pub use elbow::Part;
pub use parts::{Described, PartKind};
pub use picture::{NotPicture, Picture};
pub use scene::{Drawing, Error, FillStyle, StrokeStyle, id_of, turned};
pub use sheet::{Edit, Sheet};
pub use svg::{Link, Svg, USUAL_FONT};

/// The language of the code blocks that hold drawings. Notes have had it since before the app got
/// its name.
pub const LANGUAGE: &str = "cortex-draw";
