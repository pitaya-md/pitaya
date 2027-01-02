//! Reads a backup of Bear, and brings its notes into a vault.
//!
//! A backup is an archive with a folder for each note: its text, its files, and its dates. The text is
//! Markdown with a few marks that only Bear has, which become those of Pitaya.

mod finding;
mod import;
mod source;
mod text;

pub use finding::Finding;
pub use import::import;
pub use source::{Source, SourceError};

language::translations!();
