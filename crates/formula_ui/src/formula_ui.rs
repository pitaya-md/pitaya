//! Drawn formulas inside of notes, in place of their source until the caret goes there.

mod formulas;
mod picture;
mod source;

use gpui::App;
use workspace::{IdTaken, NoteExtension, NoteExtensions};

pub use formulas::Formulas;

/// Adds the formulas to notes. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    NoteExtensions::add(NoteExtension::new("formulas", Formulas::attach), cx)
}
