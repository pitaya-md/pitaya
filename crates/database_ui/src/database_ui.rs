//! Databases: a folder whose folder note has views. Its notes are rows, and a view shows them as
//! a table with values that change in place, as cards on a board, by day in a
//! calendar, or as tiles in a gallery.

mod across;
mod board;
mod calendar;
mod card;
mod cell;
mod filters;
mod folder_pages;
mod folders;
mod gallery;
mod group;
mod header_button;
mod lifted_card;
mod new_database;
mod open_database;
mod page;
mod peek;
mod row_drag;
mod row_templates;
mod shareable;
mod status;
mod table;
mod toolbar;

use gpui::{App, AppContext, KeyBinding, actions};
use markdown_ui::actions::Find;
use templates_ui::{TemplatesEvent, VaultTemplates};
use workspace::{IdTaken, ItemKinds, NoteHeaderItem, NoteHeaderItems, StatusItemKinds, Workspace};

use header_button::HeaderButton;

pub use open_database::{NewRow, NewRowError, OpenDatabase, Ready};
pub use page::{DatabasePage, is_database_note};
pub use shareable::ShareableDatabase;

language::translations!();

/// The id of the command that shares the database of the page. Another crate adds it.
pub const SHARE_DATABASE: &str = "database.share";

actions!(
    database,
    [
        PreviousRow,
        NextRow,
        PreviousCell,
        NextCell,
        MoveRowUp,
        MoveRowDown,
        MoveToPreviousGroup,
        MoveToNextGroup,
        /// Opens the note of a row in a tab.
        OpenRow,
        ClosePeek,
    ]
);

/// Adds the kind of tab and its commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    property_ui::init(cx);
    let in_cell = Some(cell::CELL_CONTEXT);
    let find = if cx.platform_info().is_mac() {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    cx.bind_keys([
        KeyBinding::new(find, Find, Some("DatabasePage")),
        KeyBinding::new("escape", ClosePeek, Some("DatabasePage")),
        // The editor of the note has Escape for itself.
        KeyBinding::new("shift-escape", ClosePeek, Some("DatabasePage")),
        KeyBinding::new("shift-enter", OpenRow, in_cell),
        KeyBinding::new("up", PreviousRow, in_cell),
        KeyBinding::new("down", NextRow, in_cell),
        KeyBinding::new("left", PreviousCell, in_cell),
        KeyBinding::new("right", NextCell, in_cell),
        KeyBinding::new("alt-up", MoveRowUp, in_cell),
        KeyBinding::new("alt-down", MoveRowDown, in_cell),
        KeyBinding::new("alt-left", MoveToPreviousGroup, in_cell),
        KeyBinding::new("alt-right", MoveToNextGroup, in_cell),
    ]);
    folders::init(cx)?;
    folder_pages::init(cx);
    open_database::follow_renames(cx);
    cx.observe_new::<Workspace>(|workspace, window, cx| {
        let Some(window) = window else {
            return;
        };
        let store = VaultTemplates::of(workspace.vault(), cx);
        cx.subscribe_in(&store, window, |workspace, _, event, window, cx| {
            if let TemplatesEvent::Offered(preset) = event {
                new_database::offer(preset.clone(), workspace, window, cx);
            }
        })
        .detach();
    })
    .detach();
    ItemKinds::add(DatabasePage::kind(), cx)?;
    StatusItemKinds::add(status::ShownNotes::kind(), cx)?;
    let button = NoteHeaderItem::new("database", |note, _, cx| {
        cx.new(|cx| HeaderButton::new(note, cx))
    });
    NoteHeaderItems::add(button, cx)
}
