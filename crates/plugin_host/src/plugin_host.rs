//! Runs Pitaya and Obsidian plugins on Hermes and exposes typed host requests.

mod bridge;
mod computed_style;
mod crypto;
mod database;
pub mod dom;
mod engine;
mod host;
mod intl;
#[cfg(any(test, feature = "test-support"))]
mod memory_host;
mod permission;
mod plugin;
#[cfg(test)]
mod plugin_tests;
mod protocol;
mod reply;
mod session;
mod timers;
mod vault_path;
mod watchdog;
mod worker;

pub use computed_style::browser_sheet;
pub use database::DatabaseLocation;
pub use engine::Limits;
pub use host::*;
#[cfg(any(test, feature = "test-support"))]
pub use memory_host::{MemoryHost, NoteReader, NoteSection, Server};
pub use permission::{Permission, Permissions};
pub use plugin::{
    Call, Failure, FormFactor, Manifest, OperatingSystem, Platform, Plugin, PluginError,
    PluginKind, PluginSpec, Settings, SpawnError, StopReason,
};
pub use reply::Reply;
pub use vault_path::{InvalidPath, InvalidPluginId, PluginId, VaultPath};
