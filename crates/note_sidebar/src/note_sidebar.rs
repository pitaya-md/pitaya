//! What the right sidebar shows about the open note: what links to it, and its headings.

mod backlinks;
mod outline;

use gpui::App;
use language::tr;
use workspace::{Command, Commands, IdTaken, MenuName, PanelKinds, actions::ShowPanel};

pub use backlinks::{Backlinks, LinkRow};
pub use outline::{HeadingRow, NoteRow, Outline};

language::translations!();

/// Adds the panels and their commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    PanelKinds::add(Outline::kind(), cx)?;
    PanelKinds::add(Backlinks::kind(), cx)?;
    let show = |id: &str| ShowPanel(id.into());
    let commands = [
        Command::new("view.backlinks", tr!("Show Backlinks"), show(Backlinks::ID))
            .menu(MenuName::View, 1),
        Command::new("view.outline", tr!("Show Outline"), show(Outline::ID))
            .menu(MenuName::View, 1),
    ];
    Commands::register(tr!("View"), commands, cx)
}
