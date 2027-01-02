mod default_app;
mod material;
mod menu;
mod settings;

pub(crate) use crate::absent::{
    ColorPanel, NotificationCenter, SecureInput, ask_for_notifications, bring_all_to_front,
    center_window_buttons, copy_secret, keep_full_screen_item, notification_permission,
    open_notification_settings, show_about_panel, show_alert, show_color_panel, show_popover,
};
pub(crate) use default_app::{markdown_app, open_markdown_here};
pub(crate) use material::{style_window, surface};
pub(crate) use menu::{finish_menu_bar, has_menus, show_menu};
pub(crate) use settings::{observe, settings};
