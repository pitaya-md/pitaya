//! Agent memory: short notes that agents write and recall, and that people review.
//!
//! The rules are in `docs/development/agent-memory.md`.

mod access;
mod link;
mod note;
mod reach;
pub mod recall;
pub mod store;

pub use access::{Access, AgentId, Grant, InvalidAgentId, Mode, can_be_given};
pub use note::{AgentName, InvalidAgentName, Kind, MemoryId, MemoryNote, NotAMemory, Status};
pub use reach::Reach;

language::translations!();
