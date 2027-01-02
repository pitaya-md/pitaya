//! Fuzzy matching for names and commands, and the full-text index over notes.

mod cancel;
mod codec;
mod distance;
mod document;
mod filter;
mod fold;
mod fuzzy;
mod index;
mod letters;
mod matches;
mod parallel;
mod phrase;
mod plain_text;
mod query;
mod segment;
mod snapshot;
mod store;
mod text_search;
mod tokens;

pub use cancel::{CancelToken, Cancelled};
pub use document::{Document, Note};
pub use filter::{Filter, FilterError, PreparedFilter, Subject};
pub use fuzzy::{Candidate, FuzzyMatch, FuzzySet};
pub use index::Index;
pub use matches::{Matches, Snippet, excerpt, passage_near};
pub use parallel::in_parallel;
pub use query::{FilterKey, Query, QueryToken, TokenKind, remove_token};
pub use snapshot::{Hit, SearchResults, Snapshot};
pub use store::{LoadError, SaveError};
pub use text_search::TextSearch;
pub use tokens::for_each_token as for_each_word;

language::translations!();

/// The text that a reader of the note sees, without most marks of Markdown.
pub fn plain_text(body: &str) -> String {
    plain_text::PlainText::parse(body).text
}
