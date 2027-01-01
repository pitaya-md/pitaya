//! Brings files of another app into a vault of Pitaya.
//!
//! This crate knows no other app. A crate for each of them, such as `obsidian`, reads what that app
//! left and says how each file is written. [`fit`] finds properties of the vault for the columns of its
//! databases. [`fill_folder`] does the rest: the folder appears complete or not at all. [`Findings`] and
//! [`LeftOut`] say what is different here and what did not come.

mod columns;
mod findings;
mod folder;
mod left_out;
mod progress;

pub use columns::{Added, Column, Content, Fitted, Table, fit};
pub use findings::Findings;
pub use folder::{Filled, ImportError, Incoming, fill_folder, keep_times};
pub use left_out::{LeftOut, LeftOutReason};
pub use progress::Progress;
