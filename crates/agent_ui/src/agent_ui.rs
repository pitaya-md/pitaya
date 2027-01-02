//! What a person decides about agents: the switch and the folders of a vault, how an agent connects,
//! and the tab with what agents wrote and suggested. The rules are those of `memory`.

mod add_dialog;
mod agent_dialog;
mod agent_memory;
mod changes_dialog;
mod cloud;
mod cloud_dialog;
mod connection;
mod folder_choice;
mod hunk_list;
mod memory_page;
mod pip_dialog;
mod plan_view;
mod reach;
mod settings_page;
mod status_item;
mod turn_off_dialog;
mod undo;

use gpui::App;
use language::tr;
use ui::{IconName, Toast, ToastKind};
use workspace::{Command, Commands, IdTaken, ItemKinds, Workspace};

use cloud_dialog::NotChanged;

pub use agent_memory::{AgentMemory, Inbox};
pub use connection::AgentProgram;
pub use folder_choice::FolderChoice;
pub use memory_page::{MemoryPage, Section};

language::translations!();

/// Adds the pages, the command and the item in the status bar. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    row_list::init(cx);
    settings_page::register(cx);
    status_item::register(cx)?;
    cx.observe_new::<Workspace>(|workspace, _, cx| {
        let memory = AgentMemory::of(workspace.vault(), cx);
        cx.subscribe(&memory, |workspace, _, NotChanged(problem), cx| {
            let title = tr!("The access of the agent did not change");
            let toast = Toast::new(ToastKind::Error, title).description(problem.clone());
            workspace.show_toast(toast, cx);
        })
        .detach();
    })
    .detach();
    ItemKinds::add(MemoryPage::kind(), cx)?;
    let review = Command::in_workspace(
        memory_page::COMMAND,
        tr!("Review What Agents Wrote"),
        MemoryPage::open,
    )
    .also_called(&["agent suggestions", "memories"])
    .icon(IconName::ListChecklist)
    .offered_when(|workspace, cx| AgentMemory::of(workspace.vault(), cx).read(cx).is_on());
    Commands::register(tr!("Agents"), [review], cx)
}
