//! Brings an Obsidian vault into a vault of Pitaya.
//!
//! [`Source`] reads the other vault and never writes to it. [`import`] copies its files into a new
//! folder and keeps the links right. [`Preferences`] are the settings of Obsidian that have a
//! counterpart here, for the caller to apply. [`ObsidianTheme`] turns a theme into one of Pitaya, and
//! [`ObsidianPlugin`] copies the files of a plugin.
//!
//! Obsidian is not a part of Pitaya, and this crate has nothing of its code. It only knows the files
//! that Obsidian leaves in a vault. What it returns is in the terms of Pitaya, so that the other
//! crates do not have to know where it came from.

mod config;
mod date_format;
mod findings;
mod import;
mod plugins;
mod preferences;
mod source;
mod theme;

pub use findings::{Finding, Findings};
pub use import::{Import, ImportError, Progress, import};
pub use plugins::{ObsidianPlugin, PLUGIN_FOLDER, PluginError, Trial};
pub use preferences::{
    Appearance, Attachments, DailyNotes, Preferences, PropertyKind, Scheme, Template,
};
pub use source::{LeftOut, LeftOutReason, Source, SourceError};
pub use theme::{
    ConvertedTheme, FontReason, IconReason, LeftOutFont, LeftOutIcon, LeftOutOptions,
    ObsidianTheme, PictureReason, ThemeError,
};
