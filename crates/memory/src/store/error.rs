use markdown::PatchError;
use vault::{NameError, StatePathError, VaultPath};

use super::{ChangeId, SecretKind, SuggestionId};
use crate::{AgentId, MemoryId};

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("agent memory is off for this vault on this device")]
    Off,
    #[error("the agent {0} is not connected to this vault")]
    NotConnected(AgentId),
    #[error("this agent may read the notes, but not suggest changes to them")]
    ReadOnly,
    /// The person changed what the agent may do since the access was made.
    #[error("what this agent may use has changed")]
    StaleAccess,
    #[error("agents cannot be given this folder")]
    InvalidFolder,
    #[error("agents have no access to {0}")]
    NoAccess(VaultPath),
    #[error("there is no memory {0}")]
    UnknownMemory(MemoryId),
    #[error("more than one note has the id {0}")]
    RepeatedMemory(MemoryId),
    #[error("the memory {0} is no longer active")]
    NotActive(MemoryId),
    /// The similar memories that the agent did not answer for.
    #[error("{} similar memories have no answer", .0.len())]
    Unanswered(Vec<MemoryId>),
    #[error("a title is one line of 1 to {max} characters", max = super::MAX_TITLE)]
    InvalidTitle,
    #[error("a reason is one line of 1 to {max} characters", max = super::MAX_REASON)]
    InvalidReason,
    #[error("there is no text")]
    NoText,
    #[error("the text to replace is not in the note")]
    PassageNotFound,
    #[error("the text to replace is in the note more than once")]
    PassageRepeated,
    #[error("the note already says this")]
    NothingChanged,
    #[error("the text looks like it has a {0}")]
    Secret(SecretKind),
    #[error("the text is over the limit of {max} characters", max = super::MAX_CHARACTERS)]
    TooLong,
    #[error("an agent can write {max} times a minute", max = super::MAX_WRITES_PER_MINUTE)]
    TooManyWrites,
    #[error("there is no change {0}")]
    UnknownChange(ChangeId),
    #[error("a change is kept for {days} days, and {0} is older", days = super::DAYS_KEPT)]
    NoLongerKept(ChangeId),
    #[error("the change {0} is itself an undo")]
    IsAnUndo(ChangeId),
    #[error("there is no suggestion {0}")]
    UnknownSuggestion(SuggestionId),
    #[error(transparent)]
    Properties(#[from] PatchError),
    #[error(transparent)]
    StatePath(#[from] StatePathError),
    #[error(transparent)]
    FileName(#[from] NameError),
    #[error("could not write the change: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}
