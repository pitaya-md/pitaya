//! The way of notes out of Pitaya, and into it from other apps.

mod apps;
mod export_file;
mod from_bear;
mod from_evernote;
mod from_folder;
mod from_logseq;
mod from_notion;
mod from_obsidian;
mod import_dialog;
mod job;
mod outcome;
mod parts;
mod status;
mod write_file;

use gpui::App;
use language::{Text, tr};
use workspace::{Command, Commands, IdTaken, MenuName};

use apps::{OtherApp, choose_app};
use export_file::{Format, export};
pub use from_notion::NotionServices;
use job::VaultImport;

language::translations!();

const SHOW_RESULT: &str = "import.show-result";

/// Adds the commands. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    from_notion::init(cx);
    job::init(cx);
    status::register(cx)?;
    let command = |id: &'static str, label: Text, format: Format| {
        let command = Command::in_workspace(id, label, move |workspace, window, cx| {
            export(format, workspace, window, cx);
        });
        command
            .menu(MenuName::File, 4)
            .submenu(tr!("Export"))
            .note_menu(2)
            .more_menu(2)
    };
    let cancel =
        Command::in_workspace("import.cancel", tr!("Cancel Import"), |workspace, _, cx| {
            VaultImport::of(workspace.vault(), cx).update(cx, VaultImport::cancel);
        });
    let cancel = cancel
        .offered_when(|workspace, cx| VaultImport::of(workspace.vault(), cx).read(cx).is_running());
    let result = Command::in_workspace(
        SHOW_RESULT,
        tr!("Show Import Result"),
        |workspace, window, cx| {
            let vault = workspace.vault().clone();
            VaultImport::show_last(&vault, workspace, window, cx);
        },
    );
    let result = result.offered_when(|workspace, cx| {
        let import = VaultImport::of(workspace.vault(), cx);
        import.read(cx).last().is_some()
    });
    let commands = [
        command("export.active-html", tr!("Export as HTML…"), Format::Html),
        command("export.active-pdf", tr!("Export as PDF…"), Format::Pdf),
        command("export.active-csv", tr!("Export as CSV…"), Format::Csv),
        Command::in_workspace("import.app", tr!("Import from Another App…"), choose_app)
            .menu(MenuName::File, 4),
        Command::in_workspace(
            "import.obsidian-settings",
            tr!("Use Obsidian Settings of This Vault…"),
            from_obsidian::use_settings,
        ),
        cancel,
        result,
    ];
    let apps = OtherApp::ALL.map(|app| {
        Command::in_workspace(
            app.command(),
            app.command_label(),
            move |workspace, window, cx| {
                app.start(workspace, window, cx);
            },
        )
    });
    Commands::register(
        tr!("Import and Export"),
        commands.into_iter().chain(apps),
        cx,
    )
}
