//! Canvas files in tabs: cards with text, notes, pictures and links on an endless page, and the
//! arrows between them.

mod canvas_tab;
mod look;
mod note_choice;

use gpui::{App, Context, Window};
use language::tr;
use ui::IconName;
use vault::FileName;
use workspace::{Command, Commands, IdTaken, ItemKinds, MenuName, Workspace};

pub use canvas_tab::CanvasTab;

language::translations!();

/// Adds the kind of tab and the command that makes a canvas. Call it after `workspace::init`.
pub fn init(cx: &mut App) -> Result<(), IdTaken> {
    ItemKinds::add(CanvasTab::kind(), cx)?;
    canvas_tab::bind_keys(cx);
    let new = Command::in_workspace("canvas.new", tr!("New Canvas"), new_canvas)
        .creates()
        .menu(MenuName::File, 0)
        .place_menu(0)
        .icon(IconName::LayoutTemplate);
    Commands::register(tr!("File"), [new], cx)
}

fn new_canvas(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    let Ok(name) = FileName::parse(tr!("Untitled.canvas").as_str()) else {
        return;
    };
    let path = workspace.target_folder(window, cx).join(&name);
    let vault = workspace.vault().clone();
    let created = vault.update(cx, |vault, cx| vault.create_file(path, Vec::new(), cx));
    cx.spawn_in(window, async move |this, cx| {
        let created = created.await;
        this.update_in(cx, |this, window, cx| match created {
            Ok(path) => this.open_path(path, None, window, cx),
            Err(error) => this.report(tr!("The canvas was not created").as_str(), &error, cx),
        })
        .ok();
    })
    .detach();
}
