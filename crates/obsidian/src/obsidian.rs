//! Brings an Obsidian vault into a vault of Pitaya.
//!
//! [`Source`] reads the other vault and never writes to it. [`import`] copies its files into a
//! folder and keeps the links right. [`Preferences`] are the settings of Obsidian that have a
//! counterpart here. The caller chooses which of them apply, and [`add_templates`],
//! [`add_properties`], [`Attachments`] and [`DailyNotes`] do it. [`ObsidianTheme`] turns a theme into one of Pitaya, and
//! [`ObsidianPlugin`] copies the files of a plugin.
//!
//! Obsidian is not a part of Pitaya, and this crate has nothing of its code. It only knows the files
//! that Obsidian leaves in a vault. What it returns is in the terms of Pitaya, so that the other
//! crates do not have to know where it came from. What every import needs is in the crate `import`.

mod apply;
mod config;
mod date_format;
mod finding;
mod graph;
mod hotkeys;
mod import;
mod plugins;
mod preferences;
mod source;
mod theme;

pub use self::import::import;
pub use apply::{add_properties, add_templates};
pub use finding::Finding;
pub use graph::{Graph, GraphGroup};
pub use hotkeys::Hotkey;
pub use plugins::{ObsidianPlugin, PLUGIN_FOLDER, PluginError, Trial};
pub use preferences::{
    Appearance, Attachments, DailyNotes, Preferences, PropertyKind, Scheme, Template,
};
pub use source::Source;
pub use theme::{
    ConvertedTheme, FontReason, IconReason, LeftOutFont, LeftOutIcon, LeftOutOptions,
    ObsidianTheme, PictureReason, ThemeError,
};

language::translations!();
