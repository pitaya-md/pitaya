//! Draws a note with plugins into a picture, without a window on the screen.

use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use gpui::{AppContext, HeadlessAppContext, px, size};
use plugin_host::{Manifest, PluginKind};
use plugin_ui::{PluginPackage, Plugins};
use vault::VaultPath;
use workspace::{AppStore, PanelKinds, Registered, Shell};

/// How long the plugins get to draw.
const TIME: Duration = Duration::from_secs(8);

fn package(folder: &Path) -> Result<PluginPackage, Box<dyn Error>> {
    let manifest: Manifest = serde_json::from_slice(&fs::read(folder.join("manifest.json"))?)?;
    Ok(PluginPackage {
        kind: PluginKind::Obsidian,
        folder: VaultPath::parse(&format!(".obsidian/plugins/{}", manifest.id))?,
        manifest,
        source: fs::read_to_string(folder.join("main.js"))?,
        styles: fs::read_to_string(folder.join("styles.css")).ok(),
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut arguments = env::args_os().skip(1).map(PathBuf::from);
    let (Some(vault), Some(note), Some(picture)) =
        (arguments.next(), arguments.next(), arguments.next())
    else {
        return Err("usage: draw_plugins VAULT NOTE PICTURE PLUGIN_FOLDER...".into());
    };
    let packages = arguments
        .map(|folder| package(&folder))
        .collect::<Result<Vec<_>, _>>()?;
    let note = VaultPath::parse(note.to_str().ok_or("the note has no valid name")?)?;
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(ui::Assets), || {
        gpui_platform::current_headless_renderer()
    });
    let state = picture.with_extension("state.json");
    cx.update(|cx| {
        ui::init(cx);
        settings_ui::init(cx);
        workspace::init(AppStore::load(state), cx);
        live_index::init(cx);
        plugin_ui::init(cx)
    })?;
    let window = cx.open_window(size(px(1180.), px(780.)), |window, cx| {
        cx.new(|cx| {
            let mut shell = Shell::new(window, cx);
            shell.open(vault, window, cx);
            shell
        })
    })?;
    cx.run_until_parked();
    cx.allow_parking();
    let workspace = cx.update(|cx| {
        window.update(cx, |shell, window, cx| {
            let workspace = shell.workspace()?.clone();
            workspace.update(cx, |workspace, cx| {
                workspace.open_path(note, None, window, cx);
            });
            Some(workspace)
        })
    })?;
    let workspace = workspace.ok_or("the vault did not open")?;
    cx.update(|cx| {
        let vault = workspace.read(cx).vault().clone();
        Plugins::of(&vault, cx).update(cx, |plugins, cx| {
            for package in packages {
                plugins.start(package, cx);
            }
        });
    });
    let started = Instant::now();
    while started.elapsed() < TIME {
        cx.run_until_parked();
        cx.advance_clock(Duration::from_millis(10));
        thread::sleep(Duration::from_millis(10));
    }
    cx.update_window(window.into(), |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            let panels = PanelKinds::all(cx).iter();
            let panels = panels.filter(|panel| panel.id().starts_with("plugin."));
            for id in panels.map(|panel| panel.id().clone()).collect::<Vec<_>>() {
                workspace.show_panel(&id, window, cx);
            }
        });
        window.refresh();
        window.draw(cx).clear(cx);
    })?;
    cx.capture_screenshot(window.into())?.save(picture)?;
    Ok(())
}
