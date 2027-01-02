//! Brings what Notion exports into a vault of Pitaya.
//!
//! Notion is not a part of Pitaya, and this crate has nothing of its code. It only knows the archive
//! that Notion makes when it exports pages, as HTML or as Markdown and CSV, and what the crate `notion_client` brings from an
//! account. [`Source`] reads the one and [`Account`] the other, and neither downloads anything.
//! [`import`] and [`import_account`] write the pages as notes into the vault. What every import
//! needs is in the crate `import`.
//!
//! The rules for what Notion writes come from the importer of Obsidian, see `docs/THIRD_PARTY.md`.

mod account;
mod callout;
mod column;
mod convert;
mod csv;
mod database;
mod date;
mod deduce;
mod finding;
mod import;
mod markdown_page;
mod names;
mod number;
mod report;
mod source;
mod values;

pub use self::import::import;
pub use account::{Account, import_account};
pub use finding::Finding;
pub use source::{Source, SourceError};

language::translations!();
