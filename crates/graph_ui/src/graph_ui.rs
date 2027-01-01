//! The notes of the vault and their links as a graph, in a tab.

mod answer;
mod graph_tab;
mod options;

use gpui::App;
use workspace::{
    Command, Commands, IdTaken, ItemKinds, Location, MenuName, SidebarLink, SidebarLinks,
    VaultSearch,
};

pub use graph_tab::GraphTab;
pub use options::{Group, Options};

/// Adds the tab, its button in the sidebar and the command. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    ItemKinds::add(GraphTab::kind(), cx)?;
    let link = SidebarLink::new("graph", "Graph", GraphTab::ICON, GraphTab::ID, "view.graph");
    SidebarLinks::add(link.after(VaultSearch::ID), cx)?;
    let show = Command::in_workspace("view.graph", "Show Graph", |workspace, window, cx| {
        let location = Location::new(GraphTab::ID, None, serde_json::Value::Null);
        workspace.open(location, window, cx);
    });
    let show = show.menu(MenuName::View, 1).icon(GraphTab::ICON);
    Commands::register("View", [show], cx)
}
