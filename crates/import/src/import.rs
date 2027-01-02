//! Brings files of another app into a vault of Pitaya.
//!
//! This crate knows no other app. A crate for each of them, such as `obsidian`, reads what that app
//! left and says how each file is written. [`fit`] finds properties of the vault for the columns of its
//! databases. [`Target`] does the rest: [`Target::plan`] finds a place for every file, and
//! [`Target::bring`] lets them in, each note whole, while the person goes on working. A [`Record`] keeps
//! a second import from bringing the same again. [`Import`] says what came, and its report what is
//! different here and what did not come.

mod archive;
mod bring;
mod columns;
mod csv;
mod error;
mod findings;
mod folder;
mod inline;
mod left_out;
mod links;
mod names;
mod plan;
mod progress;
mod record;
mod report;
mod times;
mod tree;

pub use archive::{Allowance, Archive, Entry, is_exceeded};
pub use bring::{Import, Written};
pub use columns::{Added, Column, Content, Fitted, Table, fit};
pub use csv::csv_records;
pub use error::ImportError;
pub use findings::Findings;
pub use folder::copy;
pub use inline::{InlineLink, between, code_at, end_of, fence_of, rewrite, tag_name};
pub use left_out::{LeftOut, LeftOutReason};
pub use links::Links;
pub use names::{Names, file_name, portable};
pub use plan::{Incoming, Plan, Target};
pub use progress::Progress;
pub use record::{Record, record_move};
pub use times::{day, keep_times, set_times};
pub use tree::{Tree, TreeError, TreeFile};
pub use zip::result::ZipError as ArchiveError;

language::translations!();
