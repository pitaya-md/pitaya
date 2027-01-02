//! Reads the `.enex` files that Evernote exports, one for each notebook, and brings their notes into a
//! vault.
//!
//! Such a file can be larger than the memory, so [`Source::read`] goes through it once and remembers
//! only the heads of the notes and where the rest is. [`import`] then reads each note and each
//! attachment at its turn. No entity that a file defines is ever expanded.

mod base64;
mod enml;
mod finding;
mod import;
mod note;
mod source;
mod xml;

pub use finding::Finding;
pub use import::import;
pub use source::{Source, SourceError};

language::translations!();
