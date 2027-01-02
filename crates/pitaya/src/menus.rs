use std::path::PathBuf;

use gpui::{App, Menu, MenuItem, SharedString, SystemMenuType, actions};
use language::tr;
use settings_ui::{Hotkeys, LanguageInUse};
use updates_ui::CheckForUpdates;
use workspace::{
    AppStore, Commands, MenuName,
    actions::{CreateVault, NewWindow, OpenRecentVault, OpenSettings, Quit},
};

const MOST_RECENT_VAULTS: usize = 10;

actions!(
    pitaya,
    [
        /// Shows the name and the version of the app.
        About,
        /// Hides the app.
        Hide,
        /// Hides every other app.
        HideOthers,
        /// Shows every app again.
        ShowAll,
        /// Puts every window of the app before those of other apps.
        BringAllToFront,
    ]
);

pub fn init(cx: &mut App) {
    cx.on_action(|_: &About, _| native_ui::show_about_panel());
    cx.on_action(|_: &BringAllToFront, _| native_ui::bring_all_to_front());
    // GPUI ends the app when Windows is asked to hide other apps.
    if cx.platform_info().is_mac() {
        cx.on_action(|_: &Hide, cx| cx.hide());
        cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
        cx.bind_keys([
            gpui::KeyBinding::new("cmd-h", Hide, None),
            gpui::KeyBinding::new("cmd-alt-h", HideOthers, None),
        ]);
    }
    show(cx);
    cx.observe_global::<Hotkeys>(show).detach();
    cx.observe_global::<LanguageInUse>(|cx| {
        show(cx);
        show_dock_menu(&recent_vaults(cx), cx);
    })
    .detach();
    let mut shown = recent_vaults(cx);
    show_dock_menu(&shown, cx);
    cx.observe_global::<AppStore>(move |cx| {
        let vaults = recent_vaults(cx);
        if shown != vaults {
            show_dock_menu(&vaults, cx);
            show(cx);
            shown = vaults;
        }
    })
    .detach();
}

/// The vaults of the last time, the latest first, and whether a window shows each of them.
fn recent_vaults(cx: &App) -> Vec<(PathBuf, bool)> {
    let state = AppStore::state(cx);
    let vaults = state.vaults.iter().take(MOST_RECENT_VAULTS);
    let vaults = vaults.map(|vault| {
        let mut windows = state.windows.iter();
        let is_open = windows.any(|window| window.vault == vault.path);
        (vault.path.clone(), is_open)
    });
    vaults.collect()
}

fn vault_items(vaults: &[(PathBuf, bool)]) -> impl Iterator<Item = MenuItem> {
    vaults.iter().map(|(path, is_open)| {
        let name = path.file_name().unwrap_or(path.as_os_str());
        let name = name.to_string_lossy().into_owned();
        MenuItem::action(name, OpenRecentVault(path.clone())).checked(*is_open)
    })
}

fn show_dock_menu(vaults: &[(PathBuf, bool)], cx: &App) {
    let mut items: Vec<_> = vault_items(vaults).collect();
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::action(tr!("New Window"), NewWindow));
    cx.set_dock_menu(items);
}

/// Puts the recent vaults after the command that makes a new one.
fn add_recent_vaults(menus: &mut [Menu], cx: &App) {
    let vaults = recent_vaults(cx);
    let new_vault = Commands::label(&CreateVault, cx);
    let is_new_vault =
        |item: &MenuItem| matches!(item, MenuItem::Action { name, .. } if *name == new_vault);
    for menu in menus.iter_mut().filter(|_| !vaults.is_empty()) {
        if let Some(place) = menu.items.iter().position(is_new_vault) {
            let recent = Menu::new(tr!("Open Recent")).items(vault_items(&vaults));
            menu.items.insert(place + 1, MenuItem::submenu(recent));
        }
    }
}

/// Puts the commands that are there now into the menu bar, with the keys that they have now.
fn show(cx: &mut App) {
    let updates = Commands::find(&CheckForUpdates, cx);
    let updates = updates.map(|command| MenuItem::action(command.label(), CheckForUpdates));
    let mut items = vec![MenuItem::action(tr!("About Pitaya"), About)];
    items.extend(updates);
    items.extend([
        MenuItem::separator(),
        MenuItem::action(Commands::label(&OpenSettings, cx), OpenSettings),
        MenuItem::separator(),
        MenuItem::os_submenu(tr!("Services"), SystemMenuType::Services),
        MenuItem::separator(),
        MenuItem::action(tr!("Hide Pitaya"), Hide),
        MenuItem::action(tr!("Hide Others"), HideOthers),
        MenuItem::action(tr!("Show All"), ShowAll),
        MenuItem::separator(),
        MenuItem::action(tr!("Quit Pitaya"), Quit),
    ]);
    let app = Menu::new("Pitaya").items(items);
    let mut menus: Vec<_> = std::iter::once(app).chain(Commands::menus(cx)).collect();
    add_recent_vaults(&mut menus, cx);
    let windows = SharedString::from(MenuName::Window.label());
    if let Some(window) = menus.iter_mut().find(|menu| menu.name == windows) {
        window.items.push(MenuItem::separator());
        let front = MenuItem::action(tr!("Bring All to Front"), BringAllToFront);
        window.items.push(front);
    }
    native_ui::set_menu_bar(menus, &Commands::menu_icons(cx), windows, cx);
}
