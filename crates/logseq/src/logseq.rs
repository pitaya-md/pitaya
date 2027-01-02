//! Reads the folder of a graph of Logseq, and brings its pages into a vault as notes.
//!
//! Every page of Logseq is a list, and stays one here. What only Logseq understands, such as references to
//! blocks and the states of tasks, becomes what Pitaya has for it. A graph that is a database comes as
//! the Markdown that Logseq exports from it.

mod block;
mod finding;
mod import;
mod inline;
mod journal;
mod page;
mod source;

pub use finding::Finding;
pub use import::import;
pub use source::{Source, SourceError};

language::translations!();
