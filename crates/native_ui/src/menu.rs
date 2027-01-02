use gpui::{
    App, Bounds, Keystroke, MouseButton, MouseUpEvent, Pixels, PlatformInput, Point, SharedString,
    Task, Window, point, px,
};
use icons::IconName;

use crate::platform;

/// A menu that the system draws.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Menu {
    pub entries: Vec<MenuEntry>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    Item(MenuItem),
    Submenu {
        label: SharedString,
        icon: Option<IconName>,
        menu: Menu,
    },
    Heading(SharedString),
    Separator,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    /// What [`show_menu`] answers with when the user chooses the item.
    pub id: usize,
    pub label: SharedString,
    /// Only macOS shows it.
    pub icon: Option<IconName>,
    pub shortcut: Option<Keystroke>,
    pub is_checked: bool,
    pub is_enabled: bool,
}

/// Where a menu opens in the window.
#[derive(Clone, Copy, Debug)]
pub enum MenuPlace {
    /// With its corner there, as a context menu does.
    At(Point<Pixels>),
    /// Below a button that shows a menu of commands.
    Below(Bounds<Pixels>),
}

/// Whether the system draws menus for this window. The app draws its own where this is `false`,
/// which is on Linux and in tests.
pub fn has_menus(window: &Window) -> bool {
    platform::has_menus(window)
}

/// Shows a menu and answers with the item that the user chooses.
///
/// `pressed` is the button whose press opened the menu. The system's menu takes its release, so
/// the window gets one here, away from all content so that nothing takes it for a click.
pub fn show_menu(
    menu: &Menu,
    place: MenuPlace,
    pressed: Option<MouseButton>,
    window: &mut Window,
    cx: &mut App,
) -> Task<Option<usize>> {
    let chosen = platform::show_menu(menu, place, window);
    window.spawn(cx, async move |cx| {
        let chosen = chosen.recv().await.ok().flatten();
        if let Some(button) = pressed {
            let release = MouseUpEvent {
                button,
                position: point(px(-1.0), px(-1.0)),
                ..MouseUpEvent::default()
            };
            cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::MouseUp(release), cx);
            })
            .ok()?;
        }
        chosen
    })
}

/// Shows the system's panel with the name, the icon and the version of the app. Only macOS has one.
pub fn show_about_panel() {
    platform::show_about_panel();
}

/// Puts the windows of the app before those of other apps, each where it is. Only macOS has this.
pub fn bring_all_to_front() {
    platform::bring_all_to_front();
}

/// Sets the app's menu bar. `icons` pairs the title of an item with its icon, which GPUI's own
/// menus have no place for. macOS lists the open windows in the menu with the title `windows`.
pub fn set_menu_bar(
    menus: Vec<gpui::Menu>,
    icons: &[(SharedString, IconName)],
    windows: SharedString,
    cx: &App,
) {
    platform::keep_full_screen_item();
    cx.set_menus(menus);
    platform::finish_menu_bar(icons, windows);
}
