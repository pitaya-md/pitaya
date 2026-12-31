//! Draws the main states of a window off screen, in the color scheme of the vault's settings.
//!
//! `cargo run -p workspace --example screenshots VAULT NOTE FOLDER` opens a copy of a vault with a
//! note and saves the images to a folder.

use std::{env, error::Error, path::PathBuf, sync::Arc, time::Duration};

use gpui::{Action, AppContext, Context, HeadlessAppContext, Window, WindowHandle, px, size};
use ui::Cancel;
use vault::VaultPath;
use workspace::{
    AppStore, Shell, VaultSearch, Workspace,
    actions::{OpenCommandPalette, SplitRight, ToggleSidebar},
};

const FADE_IN: Duration = Duration::from_millis(300);

struct Screens {
    cx: HeadlessAppContext,
    window: WindowHandle<Shell>,
    folder: PathBuf,
}

impl Screens {
    fn update(
        &mut self,
        update: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>),
    ) -> Result<(), Box<dyn Error>> {
        self.cx.update(|cx| {
            self.window.update(cx, |shell, window, cx| {
                let workspace = shell.workspace().ok_or("the vault did not open")?;
                workspace.update(cx, |workspace, cx| update(workspace, window, cx));
                Ok(())
            })
        })?
    }

    fn act(&mut self, action: impl Action) -> Result<(), Box<dyn Error>> {
        self.update(|_, window, cx| window.dispatch_action(Box::new(action), cx))
    }

    /// The first image starts what fades in, and the second shows it. Off screen, nothing asks for
    /// the frames of an animation.
    fn save(&mut self, name: &str) -> Result<(), Box<dyn Error>> {
        self.cx.run_until_parked();
        self.cx.capture_screenshot(self.window.into())?;
        self.cx.advance_clock(FADE_IN);
        self.update(|_, window, _| window.refresh())?;
        let image = self.folder.join(format!("{name}.png"));
        self.cx
            .capture_screenshot(self.window.into())?
            .save(&image)?;
        println!("saved {}", image.display());
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1).map(PathBuf::from);
    let (Some(vault), Some(note), Some(folder)) =
        (arguments.next(), arguments.next(), arguments.next())
    else {
        return Err("usage: screenshots VAULT NOTE FOLDER".into());
    };
    let note = VaultPath::parse(note.to_str().ok_or("the note has no valid name")?)?;
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(ui::Assets), || {
        gpui_platform::current_headless_renderer()
    });
    let state = folder.join("state.json");
    cx.update(|cx| {
        ui::init(cx);
        settings_ui::init(cx);
        workspace::init(AppStore::load(state), cx);
    });
    let window = cx.open_window(size(px(1180.), px(780.)), |window, cx| {
        cx.new(|cx| {
            let mut shell = Shell::new(window, cx);
            shell.open(vault, window, cx);
            shell
        })
    })?;
    cx.run_until_parked();
    let mut screens = Screens { cx, window, folder };
    screens.save("empty")?;
    screens.update(|workspace, window, cx| workspace.open_path(note, None, window, cx))?;
    screens.save("note")?;
    screens.act(OpenCommandPalette)?;
    screens.save("palette")?;
    screens.act(Cancel)?;
    screens.update(|workspace, window, cx| {
        let switcher = workspace.open_quick_switcher(window, cx);
        switcher.update(cx, |switcher, cx| switcher.set_query("ap", cx));
    })?;
    screens.save("switcher")?;
    screens.act(Cancel)?;
    screens.update(|workspace, window, cx| {
        workspace.show_panel(VaultSearch::ID, window, cx);
        if let Some(search) = workspace.panel::<VaultSearch>() {
            search.update(cx, |search, cx| search.set_query("crust", cx));
        }
    })?;
    screens.save("search")?;
    screens.act(Cancel)?;
    screens.act(SplitRight)?;
    screens.act(ToggleSidebar)?;
    screens.save("split")
}
