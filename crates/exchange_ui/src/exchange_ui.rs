//! The way of notes out of Pitaya, and into it from other apps.

mod export_file;
mod from_notion;
mod from_obsidian;
mod parts;
mod write_file;

use gpui::App;
use workspace::{Command, Commands, IdTaken, MenuName};

use export_file::{Format, export};
pub use from_notion::NotionServices;

/// Adds the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    from_notion::init(cx);
    let command = |id: &'static str, label: &'static str, format: Format| {
        let command = Command::in_workspace(id, label, move |workspace, window, cx| {
            export(format, workspace, window, cx);
        });
        command
            .menu(MenuName::File, 4)
            .submenu("Export")
            .note_menu(2)
            .more_menu(2)
    };
    let obsidian = Command::in_workspace(
        "import.obsidian",
        "Import from Obsidian…",
        from_obsidian::choose_vault,
    );
    let notion = Command::in_workspace("import.notion", "Import from Notion…", from_notion::start);
    let commands = [
        command("export.active-html", "Export as HTML…", Format::Html),
        command("export.active-pdf", "Export as PDF…", Format::Pdf),
        command("export.active-csv", "Export as CSV…", Format::Csv),
        obsidian.menu(MenuName::File, 4),
        notion.menu(MenuName::File, 4),
        Command::in_workspace(
            "import.obsidian-settings",
            "Use Obsidian Settings of This Vault…",
            from_obsidian::use_settings,
        ),
    ];
    Commands::register("Import and Export", commands, cx)
}
