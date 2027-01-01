//! Brings what Notion exports into a vault of Pitaya.
//!
//! Notion is not a part of Pitaya, and this crate has nothing of its code. It only knows the archive
//! that Notion makes when it exports pages as HTML. [`Source`] reads that archive and never downloads
//! anything. [`import`] writes its pages as notes into a new folder. What every import needs is in the
//! crate `import`.
//!
//! The rules for what Notion writes come from the importer of Obsidian, see `docs/THIRD_PARTY.md`.

mod archive;
mod convert;
mod dom;
mod finding;
mod import;
mod inline;
mod names;
mod source;

pub use self::import::{Import, import};
pub use finding::Finding;
pub use source::{Source, SourceError};
