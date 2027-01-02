use language::tr;
use markdown::PatchError;
use vault::{NameError, StatePathError, VaultPath};

use super::{ChangeId, SecretKind, SuggestionId};
use crate::{AgentId, MemoryId};

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("{}", tr!("agent memory is off for this vault on this device"))]
    Off,
    #[error("{}", tr!("the agent {agent} is not connected to this vault", agent = .0))]
    NotConnected(AgentId),
    #[error("{}", tr!("this agent may read the notes, but not suggest changes to them"))]
    ReadOnly,
    /// The person changed what the agent may do since the access was made.
    #[error("{}", tr!("what this agent may use has changed"))]
    StaleAccess,
    #[error("{}", tr!("agents cannot be given this folder"))]
    InvalidFolder,
    #[error("{}", tr!("agents have no access to {path}", path = .0))]
    NoAccess(VaultPath),
    #[error("{}", tr!("there is no memory {id}", id = .0))]
    UnknownMemory(MemoryId),
    #[error("{}", tr!("more than one note has the id {id}", id = .0))]
    RepeatedMemory(MemoryId),
    #[error("{}", tr!("the memory {id} is no longer active", id = .0))]
    NotActive(MemoryId),
    /// The similar memories that the agent did not answer for.
    #[error("{}", tr!("{count} similar memories have no answer", count = .0.len()))]
    Unanswered(Vec<MemoryId>),
    #[error("{}", tr!("a title is one line of 1 to {max} characters", max = super::MAX_TITLE))]
    InvalidTitle,
    #[error("{}", tr!("a reason is one line of 1 to {max} characters", max = super::MAX_REASON))]
    InvalidReason,
    #[error("{}", tr!("there is no text"))]
    NoText,
    #[error("{}", tr!("the text to replace is not in the note"))]
    PassageNotFound,
    #[error("{}", tr!("the text to replace is in the note more than once"))]
    PassageRepeated,
    #[error("{}", tr!("the note already says this"))]
    NothingChanged,
    #[error("{}", tr!("the text looks like it has a {kind}", kind = .0))]
    Secret(SecretKind),
    #[error(
        "{}",
        tr!("the text is over the limit of {max} characters", max = super::MAX_CHARACTERS)
    )]
    TooLong,
    #[error(
        "{}",
        tr!("an agent can write {max} times a minute", max = super::MAX_WRITES_PER_MINUTE)
    )]
    TooManyWrites,
    #[error("{}", tr!("there is no change {id}", id = .0))]
    UnknownChange(ChangeId),
    #[error(
        "{}",
        tr!("a change is kept for {days} days, and {id} is older", id = .0, days = super::DAYS_KEPT)
    )]
    NoLongerKept(ChangeId),
    #[error("{}", tr!("the change {id} is itself an undo", id = .0))]
    IsAnUndo(ChangeId),
    #[error("{}", tr!("there is no suggestion {id}", id = .0))]
    UnknownSuggestion(SuggestionId),
    #[error(transparent)]
    Properties(#[from] PatchError),
    #[error(transparent)]
    StatePath(#[from] StatePathError),
    #[error(transparent)]
    FileName(#[from] NameError),
    #[error("{}", tr!("could not write the change: {error}", error = .0))]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}
