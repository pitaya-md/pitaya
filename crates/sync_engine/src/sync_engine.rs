//! Keeps an open vault and its copy on the sync server equal, without losing text that a person
//! wrote.
//!
//! [`Engine`] does the work step by step, and everything it does can stop at any point and go on
//! after a restart. [`Sync`] runs an engine on its own thread. [`link`] decides which vault on which
//! server a folder belongs to.

mod activity;
mod agent_undo;
mod apply;
mod arrivals;
mod borrowed_vault;
mod compare;
mod engine;
mod erase;
mod error;
mod keys;
pub mod known_access;
mod likeness;
mod lineage;
pub mod link;
mod live;
mod local;
mod lost;
mod moves;
mod note_rules;
mod open_conflicts;
mod origins;
mod push;
mod readers;
mod remote;
mod resolve;
mod room_text;
mod running;
mod server_history;
mod starts;
mod status;
mod store;
mod trades;
mod written_again;

pub use activity::{Activity, ActivityKind};
pub use agent_undo::{Run, Undone, undo_runs};
pub use engine::{Engine, EngineOptions, NoOpenNotes, OpenNotes};
pub use error::Error;
pub use keys::ChangedKey;
pub use known_access::{
    Permission, UnknownAccess, access_from, can_write, follow_known_access, limits_of,
};
pub use live::LiveRole;
pub use local::moved_entries;
pub use resolve::{ConflictVersions, Resolution, ResolveError};
pub use running::Sync;
pub use server_history::ServerHistory;
pub use status::{Phase, Problem, Status, WaitingFile};
pub use store::read_log;
pub use trades::{Closed, Held};

language::translations!();
