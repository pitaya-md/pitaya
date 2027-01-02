//! The notes of the vault and their links as a graph, in a tab.

mod answer;
mod graph_tab;
mod options;

use gpui::App;
use language::tr;
use ui::IconName;
use workspace::{
    Command, Commands, IdTaken, ItemKinds, Location, MenuName, SidebarLink, SidebarLinks,
};

pub use graph_tab::GraphTab;
pub use options::{Group, LocalLinks, Options};

language::translations!();

/// Adds the tabs, a button in the sidebar and the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    ItemKinds::add(GraphTab::kind(), cx)?;
    ItemKinds::add(GraphTab::local_kind(), cx)?;
    let link = SidebarLink::new(
        "graph",
        tr!("Graph"),
        GraphTab::ICON,
        GraphTab::ID,
        "view.graph",
    );
    SidebarLinks::add(link, cx)?;
    let show = Command::in_workspace("view.graph", tr!("Show Graph"), |workspace, window, cx| {
        let location = Location::new(GraphTab::ID, None, serde_json::Value::Null);
        workspace.open(location, window, cx);
    });
    let show = show.menu(MenuName::View, 1).icon(GraphTab::ICON);
    let show_local = Command::in_workspace(
        "view.local-graph",
        tr!("Open Local Graph"),
        GraphTab::open_local,
    );
    let show_local = show_local
        .menu(MenuName::View, 1)
        .note_menu(1)
        .more_menu(3)
        .icon(GraphTab::ICON);
    let animate = Command::in_workspace(
        "graph.animate",
        tr!("Animate Graph"),
        GraphTab::animate_active,
    )
    .icon(IconName::Play);
    Commands::register(tr!("View"), [show, show_local, animate], cx)
}
