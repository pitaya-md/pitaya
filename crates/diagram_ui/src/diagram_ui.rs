//! Drawings and Mermaid diagrams inside of notes, in place of the code blocks that hold them.

mod blocks;
mod board;
mod layer;
mod look;
mod source;
mod tab;
mod view;
mod viewer;
mod words;

use gpui::App;
use workspace::{IdTaken, NoteExtension, NoteExtensions};

pub use blocks::Diagrams;
pub use board::DrawingBoard;
pub use view::{DiagramView, State};
pub use viewer::DiagramViewer;

language::translations!();

/// Adds the pictures to notes, the board that changes drawings, and the tab of a diagram. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    board::init(cx)?;
    tab::init(cx)?;
    let diagrams = NoteExtension::new("diagrams", Diagrams::attach);
    NoteExtensions::add(diagrams.for_any_file(), cx)
}
