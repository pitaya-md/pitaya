//! Comment threads on parts of a note.
//!
//! The threads of `Folder/Note.md` are in `.pitaya/comments/Folder/Note.md.json`, so the note stays
//! plain Markdown. `@pitaya/comments` defines the format, which the mobile app shares. A thread
//! finds its text by an [`Anchor`], and two devices that change different messages merge.

mod anchor;
mod mentions;
mod store;
mod threads;

pub use anchor::Anchor;
pub use mentions::{Mention, Part, find_mentions, mention, mentioned, parts, stored, typed};
pub use store::{Error, change, commented_notes, holds, read, relocate, sidecar};
pub use threads::{Comments, LOCAL_AUTHOR, Message, News, Thread};
