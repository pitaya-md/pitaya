//! The marketplace of plugins and themes, and what installs, updates and removes them.
//!
//! Everything blocks, so call it from a background thread. Nothing here turns a plugin on.

mod browse;
mod catalog;
mod entry;
mod install;
mod readme;
mod release;
mod version;
mod web;

pub use browse::{Browse, Group, GroupKind, Sort};
pub use catalog::{Blocked, Blocks, Catalog, ListError, Refusal};
pub use entry::{Entry, EntryId, InvalidEntryId, Kind, Listing, Repository};
pub use install::{InstallError, clean_up, uninstall};
pub use readme::fetch_readme;
pub use release::{Package, PackageError};
pub use version::is_newer;
pub use web::{HttpWeb, Web, WebError};

language::translations!();
