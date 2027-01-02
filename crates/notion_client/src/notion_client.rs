//! Reads the pages of a Notion account over its API into a folder of this computer, outside of any
//! vault.
//!
//! [`Client`] asks and [`Imports`] owns the folder. What is in it stays when a download stops, so that
//! it can go on later, and the key that it needs is in the keychain for exactly as long. This crate
//! keeps what Notion answers and does not turn it into notes.

mod client;
mod crawl;
mod error;
mod files;
mod folder;
mod id;
mod imports;
mod items;
mod progress;
mod web;

pub use client::{Account, Client, Pace};
pub use crawl::Summary;
pub use error::{Error, Result};
pub use files::{FileState, StoredFile};
pub use folder::{Block, DatabaseRecord, PageContent, PageRecord, Problem, SourceRecord};
pub use id::Id;
pub use imports::{Choice, Download, Imports, Root, Unfinished};
pub use items::{Item, ItemKind, Parent};
pub use progress::Progress;
pub use web::{Answer, HttpWeb, Request, Web};

language::translations!();
