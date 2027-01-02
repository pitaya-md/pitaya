//! What a vault keeps of its past: earlier texts of the notes, and the deleted notes, with a look
//! into them before they come back.

mod change_list;
mod change_row;
mod day_row;
mod days;
mod deleted_notes;
mod dialog;
mod note_history;
mod note_preview;
mod rail_row;
mod remote;
mod timeline;

use gpui::App;
use language::tr;
use ui::IconName;
use workspace::{Command, Commands, IdTaken, MenuName};

language::translations!();

pub use change_list::ChangeList;
pub use change_row::change_row;
pub use day_row::DayRow;
pub use days::{day_name, local};
pub use deleted_notes::DeletedNotes;
pub use dialog::{ListDialog, Page, message, sheet};
pub use note_history::NoteHistory;
pub use note_preview::NotePreview;
pub use rail_row::{Dot, RailRow};
pub use remote::{RemoteDeleted, RemoteHistory, RemoteVersion, RemoteVersions};

/// Adds the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    let commands = [
        Command::in_workspace(
            "sync.show-version-history",
            tr!("Version History…"),
            NoteHistory::open,
        )
        .menu(MenuName::File, 5)
        .note_menu(1)
        .more_menu(3)
        .icon(IconName::History),
        Command::in_workspace(
            "sync.open-deleted",
            tr!("Deleted Notes…"),
            DeletedNotes::open,
        )
        .menu(MenuName::File, 5)
        .icon(IconName::Trash),
        Command::in_workspace(
            "vault.empty-deleted",
            tr!("Empty Deleted Notes…"),
            DeletedNotes::empty,
        )
        .menu(MenuName::File, 5),
    ];
    Commands::register(tr!("File"), commands, cx)
}
