//! The settings window, and what applies settings to the running app: its theme and its shortcuts.

mod active_vault;
mod app_language;
mod appearance;
mod choice_card;
mod config;
mod dialog;
mod fields_page;
mod form;
mod hotkeys;
mod hotkeys_page;
mod known_vaults;
mod markdown_files;
mod notification_permission;
mod page_parts;
mod pages;
mod store;
mod text_setting;
mod theme_assets;
mod theme_options;
mod themes;
mod window;

use gpui::{App, KeyBinding, actions};
use ui::{SelectNext, SelectPrevious};

pub use active_vault::{
    active_vault, has_command, run_command, run_in_vault_window, set_active_vault,
};
pub use app_language::{LanguageInUse, follow_language};
pub use appearance::{is_dark, theme_for};
pub use choice_card::ChoiceCard;
pub use config::{DeviceConfig, LoadedConfig, VaultConfig};
pub use dialog::{DialogHeader, Disclosure};
pub use fields_page::{BROWSE_THEMES, provide_control, provide_fields};
pub use form::{SettingsRow, SettingsSection, SettingsSummary};
pub use hotkeys::{Command, Hotkeys, Recorded, recorded};
pub use known_vaults::{
    KnownVault, KnownVaults, LocalVaults, VaultElsewhere, VaultGroup, VaultGroups, VaultRequest,
    VaultsSync, create_vault,
};
pub use page_parts::{PagePart, PartPlace};
pub use pages::{PageGroup, SettingsPage, SettingsPages};
pub use store::SettingsStore;
pub use themes::InstalledTheme;
pub use window::{
    SettingsWindow, open_asking_dialog, open_dialog, open_settings, open_settings_and,
};

language::translations!();

actions!(
    settings_ui,
    [
        /// Closes the settings window.
        CloseSettings,
        /// Moves the focus to the field that finds settings.
        FindSetting,
    ]
);

/// Adds the pages of the app and the keys of the window. Call it once, after `ui::init`.
pub fn init(cx: &mut App) {
    const WINDOW: Option<&str> = Some(window::CONTEXT);
    const IN_SIDEBAR: Option<&str> = Some("SettingsSidebar > Editor");
    let (close, find) = if cx.platform_info().is_mac() {
        ("cmd-w", "cmd-f")
    } else {
        ("ctrl-w", "ctrl-f")
    };
    cx.bind_keys([
        KeyBinding::new(close, CloseSettings, WINDOW),
        KeyBinding::new(find, FindSetting, WINDOW),
        KeyBinding::new("up", SelectPrevious, IN_SIDEBAR),
        KeyBinding::new("down", SelectNext, IN_SIDEBAR),
    ]);
    pages::register_own(cx);
    notification_permission::init(cx);
    markdown_files::init(cx);
}
