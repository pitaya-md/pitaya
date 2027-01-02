//! Canvas files in tabs: cards with text, notes, pictures and links on an endless page, and the
//! arrows between them. Nothing here changes a file.

mod canvas_tab;
mod look;

use gpui::App;
use workspace::{IdTaken, ItemKinds};

pub use canvas_tab::CanvasTab;

/// Adds the kind of tab. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    ItemKinds::add(CanvasTab::kind(), cx)
}
