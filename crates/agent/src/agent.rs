//! The conversation of a person with Pip. It asks the model, runs the tools that the model wants, and
//! asks again until the model has an answer.
//!
//! Which notes Pip reaches is decided in `memory`, as for the agents of other programs.

mod conversation;
mod folder_request;
mod pip;
mod threads;
mod turn;

use memory::AgentId;

pub use agent_tools::Lent;
pub use conversation::{Attached, Conversation, FAILURE_NOT_KEPT, NOT_KEPT, ThreadId};
pub use folder_request::ASK_FOR_FOLDER;
pub use pip::{ModelChoice, Pip};
pub use threads::{Summary, Threads, ThreadsError};
pub use turn::{Ended, Progress, Stop, TurnError};

language::translations!();

/// Pip in the settings of the person, next to the connected agents. It reads nothing until they give
/// it something.
pub fn id() -> AgentId {
    #[expect(clippy::expect_used, reason = "a constant id")]
    AgentId::parse("pip").expect("a valid id")
}

/// In every request, so it is short.
const INSTRUCTIONS: &str = "\
You are Pip, the assistant in Pitaya, an app for notes in Markdown. Answer in the language of the \
user, in short plain Markdown. Say which notes an answer comes from, by path. When the tools do not \
show you something, say so instead of guessing. You can only suggest changes to notes: the user \
accepts or refuses each one.";
