//! What the system draws itself: window materials, menus, alerts, popovers, notifications, and the settings that the controls drawn by `ui` follow. Only this crate calls AppKit and Windows.

#[cfg(not(target_os = "macos"))]
mod absent;
mod alert;
mod backdrop;
mod color_panel;
mod default_app;
mod material;
mod menu;
mod notifications;
#[cfg_attr(target_os = "macos", path = "macos/platform.rs")]
#[cfg_attr(target_os = "windows", path = "windows/platform.rs")]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows")),
    path = "unsupported/platform.rs"
)]
mod platform;
mod secrets;
mod settings;
mod window;

pub use alert::{Alert, AlertButton, ButtonRole, show_alert, show_popover};
pub use backdrop::{Backdrop, BackdropStyle};
pub use color_panel::{ColorPanel, show_color_panel};
pub use default_app::MarkdownApp;
pub use material::Material;
pub use menu::{
    Menu, MenuEntry, MenuItem, MenuPlace, bring_all_to_front, has_menus, set_menu_bar,
    show_about_panel, show_menu,
};
pub use notifications::{Notification, NotificationPermission, Notifications};
pub use secrets::{SecureInput, copy_secret};
pub use settings::{Settings, SidebarSize, SystemSettings, allow_material, init, settings};
pub use window::center_window_buttons;
