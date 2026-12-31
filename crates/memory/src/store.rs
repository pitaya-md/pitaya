//! Writes memories so that a person can see, accept, correct or undo each one.
//!
//! Every write is recorded in a change file before it reaches a note, and a crash at any point is
//! repaired by the next call. Any number of processes can use the store of one vault.

mod change;
mod doubts;
mod error;
mod hunks;
mod review;
mod secret;
mod session;
mod settings;
mod suggestions;
#[cfg(test)]
mod tests;
mod text;

use jiff::Timestamp;
use vault::{Revision, Vault, VaultPath};

pub use change::{
    Action, Change, ChangeId, DifferenceKind, DifferenceLine, NoteChange, Reason, RunId,
    Suggestion, SuggestionId, difference,
};
pub use doubts::{Decision, Disputed, Doubt};
pub use error::{Result, StoreError};
pub use hunks::{Hunk, SuggestionReview};
pub use review::{Divergence, Past, PastState, Stored, Undone, UndoneRun, Unreviewed};
pub use secret::SecretKind;
pub use settings::{
    Settings, connect, disconnect, follow_folders, set_memory_folder, turn_off, turn_on,
};
pub use suggestions::{Answered, OpenSuggestion};
pub use text::{NewMemory, TextEdit, replace_passages};

use session::{MemoryFile, Session};
use text::{set, set_status, set_unreviewed, with_edits, with_properties};

use crate::{Access, MemoryId, Status};

/// The length of a whole memory, properties included.
pub const MAX_CHARACTERS: usize = 8_000;
pub const MAX_TITLE: usize = 120;
pub const MAX_REASON: usize = 200;
pub const MAX_WRITES_PER_MINUTE: usize = 30;
/// How long a change can be undone. One that waits for a review is kept until then.
pub const DAYS_KEPT: i64 = 30;

/// The memories of one vault. Every call fails with [`StoreError::Off`] while the feature is off, and
/// then touches nothing. Every call blocks.
#[derive(Clone)]
pub struct Store {
    vault: Vault,
    run: Option<RunId>,
}

/// What an agent decided about a memory that is similar to its new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Both are true and stay.
    Different(MemoryId),
    /// The new memory takes its place.
    Superseded(MemoryId),
    /// Only one of the two is true, and the agent cannot tell which. The person decides.
    Disagrees(MemoryId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub change: ChangeId,
    pub memory: MemoryId,
    pub path: VaultPath,
    pub revision: Revision,
}

impl Store {
    pub fn new(vault: Vault) -> Self {
        Self { vault, run: None }
    }

    /// For an agent. What it writes and suggests here can be undone together.
    pub fn for_run(vault: Vault, run: RunId) -> Self {
        Self {
            vault,
            run: Some(run),
        }
    }

    /// Stores a memory. `similar` is what recall found for it, and `verdicts` must answer for each
    /// one. Verdicts may supersede other memories too. Superseding is all or nothing.
    pub fn create(
        &self,
        access: &Access,
        memory: &NewMemory,
        similar: &[MemoryId],
        verdicts: &[Verdict],
    ) -> Result<Written> {
        let session = Session::begin_for_agent(&self.vault, access)?;
        let unanswered: Vec<_> = similar
            .iter()
            .copied()
            .filter(|id| !verdicts.iter().any(|verdict| verdict.memory() == *id))
            .collect();
        if !unanswered.is_empty() {
            return Err(StoreError::Unanswered(unanswered));
        }

        let mut superseded: Vec<MemoryId> = Vec::new();
        let mut disputed: Vec<MemoryId> = Vec::new();
        for verdict in verdicts {
            let (list, id) = match verdict {
                Verdict::Superseded(id) => (&mut superseded, *id),
                Verdict::Disagrees(id) => (&mut disputed, *id),
                Verdict::Different(_) => continue,
            };
            if !list.contains(&id) {
                list.push(id);
            }
        }
        disputed.retain(|id| !superseded.contains(id));
        let memories = if superseded.is_empty() && disputed.is_empty() {
            session.refresh()?;
            Vec::new()
        } else {
            session.memories()?
        };
        let active = |ids: Vec<MemoryId>| {
            let found = ids.into_iter().map(|id| active(&memories, id));
            found.collect::<Result<Vec<_>>>()
        };
        let (superseded, disputed) = (active(superseded)?, active(disputed)?);

        let id = MemoryId::generate();
        let time = Timestamp::now();
        let links = |memories: &[MemoryFile]| {
            let paths = memories.iter().map(|memory| &memory.path);
            paths.map(|path| session.link(path)).collect()
        };
        let (supersedes, disagrees_with) = (links(&superseded), links(&disputed));
        let after = memory.compose(id, &access.author(), time, supersedes, disagrees_with)?;
        text::check_secrets("", &after)?;
        text::check_length("", &after)?;
        let name = memory.file_name()?;
        let path = session.free_path(&name);
        let others = superseded
            .into_iter()
            .map(|memory| {
                let changes = [set_status(Status::Superseded), set_unreviewed()];
                let after = with_properties(&memory.file, &changes)?;
                Ok(memory.changed_to(after))
            })
            .collect::<Result<Vec<_>>>()?;

        session.write(
            id,
            Change {
                id: ChangeId::generate(),
                time,
                agent: Some(access.author()),
                run: self.run,
                action: if others.is_empty() {
                    Action::Create
                } else {
                    Action::Supersede
                },
                note: NoteChange {
                    memory: Some(id),
                    path,
                    before: None,
                    after: Some(after),
                },
                others,
            },
        )
    }

    /// Changes the text of an active memory. The edits apply to the note as it is now, in order, so
    /// what the person wrote elsewhere in it stays. They cannot reach the properties.
    pub fn update(&self, access: &Access, memory: MemoryId, edits: &[TextEdit]) -> Result<Written> {
        self.change_one(access, memory, Action::Update, |file| {
            let edited = with_edits(file, edits)?;
            if edited == file {
                return Err(StoreError::NothingChanged);
            }
            let author = markdown::Value::String(access.agent().to_string());
            with_properties(&edited, &[set("agent", author), set_unreviewed()])
        })
    }

    /// Marks a memory as no longer true, without a new one in its place.
    pub fn retire(&self, access: &Access, memory: MemoryId) -> Result<Written> {
        self.change_one(access, memory, Action::Retire, |file| {
            with_properties(file, &[set_status(Status::Superseded), set_unreviewed()])
        })
    }

    fn change_one(
        &self,
        access: &Access,
        id: MemoryId,
        action: Action,
        change: impl FnOnce(&str) -> Result<String>,
    ) -> Result<Written> {
        let session = Session::begin_for_agent(&self.vault, access)?;
        let memory = active(&session.memories()?, id)?;
        let after = change(&memory.file)?;
        text::check_secrets(&memory.file, &after)?;
        text::check_length(&memory.file, &after)?;
        session.write(
            id,
            Change {
                id: ChangeId::generate(),
                time: Timestamp::now(),
                agent: Some(access.author()),
                run: self.run,
                action,
                note: memory.changed_to(after),
                others: Vec::new(),
            },
        )
    }
}

impl Verdict {
    fn memory(self) -> MemoryId {
        match self {
            Self::Different(id) | Self::Superseded(id) | Self::Disagrees(id) => id,
        }
    }
}

fn active(memories: &[MemoryFile], id: MemoryId) -> Result<MemoryFile> {
    let mut found = memories.iter().filter(|memory| memory.note.id == id);
    let memory = found.next().ok_or(StoreError::UnknownMemory(id))?;
    if found.next().is_some() {
        return Err(StoreError::RepeatedMemory(id));
    }
    if memory.note.status != Status::Active {
        return Err(StoreError::NotActive(id));
    }
    Ok(memory.clone())
}
