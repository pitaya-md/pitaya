//! What only macOS has.

use gpui::{App, Bounds, Pixels, Task, Window};

use crate::{Alert, Notification, NotificationPermission};

pub(crate) fn show_alert(_: &Alert, _: &mut Window, _: &mut App) -> Option<Task<Option<usize>>> {
    None
}

pub(crate) fn show_popover(
    _: &Alert,
    _: Bounds<Pixels>,
    _: &mut Window,
    _: &mut App,
) -> Option<Task<Option<usize>>> {
    None
}

pub(crate) fn center_window_buttons(_: Pixels, _: Pixels, _: &Window) {}

pub(crate) fn show_about_panel() {}

pub(crate) fn bring_all_to_front() {}

#[cfg(not(target_os = "windows"))]
pub(crate) enum ColorPanel {}

#[cfg(not(target_os = "windows"))]
pub(crate) fn show_color_panel(
    _: [u8; 3],
    _: async_channel::Sender<[u8; 3]>,
    _: &Window,
) -> Option<ColorPanel> {
    None
}

pub(crate) fn keep_full_screen_item() {}

pub(crate) enum NotificationCenter {}

impl NotificationCenter {
    pub(crate) fn new() -> Option<Self> {
        None
    }

    pub(crate) fn show(&self, _: Notification) {
        match *self {}
    }

    pub(crate) fn dismiss(&self, _: String) {
        match *self {}
    }
}

pub(crate) fn notification_permission(_: &App) -> Task<NotificationPermission> {
    Task::ready(NotificationPermission::Unknown)
}

pub(crate) fn ask_for_notifications(_: &App) -> Task<()> {
    Task::ready(())
}

pub(crate) fn open_notification_settings(_: &App) {}

pub(crate) enum SecureInput {}

impl SecureInput {
    pub(crate) fn start(_: &Window) -> Option<Self> {
        None
    }
}

pub(crate) fn copy_secret(_: &str, _: &Window) -> bool {
    false
}
