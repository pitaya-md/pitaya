//! Notes that several people edit at once. It joins the text of an open note, the connection to the
//! others and what sync does with the file, and shows who is there.
//!
//! A note is shared while it shows, when the server offers it. Without a connection it syncs as a
//! file, like any other.

mod cursors;
mod live_note;
mod people;
mod versions;

use gpui::App;
use workspace::{IdTaken, NoteExtension, NoteExtensions, StatusItemKinds};

pub use cursors::Cursors;
pub use live_note::LiveNote;
pub use people::People;

language::translations!();

/// Shares the notes that show. Call it after `workspace::init` and `sync_ui::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    versions::init(cx);
    NoteExtensions::add(NoteExtension::new("live", Cursors::attach), cx)?;
    StatusItemKinds::add(People::kind(), cx)
}
