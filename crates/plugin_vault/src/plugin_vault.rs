//! An open vault as its plugins see it, for every app that runs them: its files and notes, what is
//! installed and turned on, and what plugins keep or ask from the web. What an app shows, and what
//! only its main thread knows, stays in the `Host` of that app.

mod files;
mod installed;
mod notes;
mod secrets;
mod storage;
mod web;

pub use files::{Files, failure, plugin_path, vault_change};
pub use installed::{
    BrokenPlugin, Found, InstallError, InstalledPlugin, PluginPackage, Switch, Switches,
    Unaccepted, are_among_own, granted, list,
};
pub use notes::{Notes, plugin_bookmarks};
pub use secrets::Secrets;
pub use storage::{DueSave, Storage};
pub use web::Web;

language::translations!();
