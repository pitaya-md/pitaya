//! How the notes of a vault relate: links and backlinks, tags, tasks, properties, headings,
//! aliases and bookmarks.
//!
//! [`Index`] reads the notes and follows the changes of the vault in the background. Its
//! [`Snapshot`]s are cheap to share, and every question about the vault is a method of one.

mod bookmarks;
mod cache;
mod complete;
mod extract;
mod file_ids;

language::translations!();
#[cfg(test)]
mod fixtures;
mod incoming;
mod index;
mod link_suggestions;
mod links;
mod moves;
mod note;
mod pictures;
mod relink;
mod rename;
mod search_document;
mod snapshot;
mod spelling;
mod tags;
mod target;
mod tasks;
mod update;

use language::tr;
use std::io;

pub use bookmarks::{Bookmark, Bookmarks, BookmarksError};
pub use complete::{
    FileSuggestion, HeadingSuggestion, LinkableBlock, NameSuggestion, TagSuggestion, file_label,
    linkable_blocks,
};
pub use incoming::{IncomingError, IncomingLinks};
pub use index::Index;
pub use link_suggestions::{HeadingLinkSuggestion, LinkSuggestion, WantedLink};
pub use links::{Backlinks, MissingLink, MissingNote, new_note_path};
pub use moves::{Move, Moves};
pub use note::{Block, Heading, Link, LinkSyntax, Note, Schedule, Subpath, Task};
pub use pictures::find_picture;
pub use relink::UnwritableLink;
pub use rename::{
    FailedEdit, FailedEditReason, NoteEdit, RenameError, RenamePlan, RenameReport, in_parallel,
    interrupted_moves, resume_rename,
};
pub use search_document::{SearchText, search_document};
pub use snapshot::{NoteFile, Snapshot};
pub use tags::{TagNode, TagTree};
pub use tasks::{INBOX, NoteTask, TaskGroups};

#[derive(Debug, thiserror::Error)]
pub enum IndexError {
    #[error(transparent)]
    Collation(#[from] properties::CollationError),
    #[error("{}", tr!("could not save the notes index: {error}", error = .0))]
    Save(#[source] io::Error),
}
