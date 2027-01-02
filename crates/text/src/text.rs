//! The text of a document, without the toolkit that shows it: snapshots, changes, selections, undo
//! history and search.

mod buffer;
mod change;
mod find;
mod history;
mod pairs;
mod selection;
mod snapshot;
mod table;

pub use buffer::{Buffer, LineEnding, Origin, Transaction};
pub use change::{Bias, ChangeSet, Edit, EditError};
pub use find::{FindError, FindOptions, FindQuery, moved_matches};
pub use history::EditKind;
pub use pairs::{Closers, PairTarget, Pairs, TypedPair, empty_pair_around};
pub use selection::{Selection, Selections};
pub use snapshot::{Snapshot, Version};
pub use table::{CellEdit, TableChange, TableEdit};

language::translations!();
