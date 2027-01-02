//! The settings of Pitaya, without any interface.
//!
//! A vault keeps its settings in `.pitaya/app.json` and its shortcuts in `.pitaya/hotkeys.json`, so
//! they follow the notes to every device. What belongs to one computer is in the app's own folder.
//! `fixtures/settings` holds what the files of earlier versions look like.

mod app_file;
mod device;
mod error;
mod exclusions;
mod field;
mod file;
mod files;
mod hotkeys;
mod search;
mod shortcut;
mod value;

pub use app_file::write_app_file;
pub use device::{DeviceFile, Watcher};
pub use error::{Error, Result};
pub use exclusions::Exclusions;
pub use field::{Entry, Field, FieldInfo, Page};
pub use file::{SettingsFile, VaultFile};
pub use files::{
    AppearanceSettings, DailyNotesSettings, DeviceAppearance, DeviceGeneral, DeviceSettings,
    EditorSettings, FilesSettings, GeneralSettings, PluginsSettings, TasksSettings,
    TemplatesSettings, UpdatesSettings, VaultSettings,
};
pub use hotkeys::{Assignment, Hotkey, Override, Overrides, Scope};
pub use search::{Match, search};
pub use shortcut::Shortcut;
pub use value::{
    AppLanguage, Choice, ColorScheme, DatePattern, DefaultReminder, FontFamily, FontSize,
    ImageStorage, LineHeight, Number, SaveInterval, Stored, TabSize, TextWidth, UpdateChannel,
    WorkspaceMode,
};

language::translations!();
