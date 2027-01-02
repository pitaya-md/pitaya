use std::collections::{BTreeSet, HashMap};

use jiff::Timestamp;
use language::{Text, tr};
use memory::{
    AgentName, Kind, MemoryNote,
    store::{Action, NoteChange, Past, PastState, RunId},
};
use vault::VaultPath;

use super::words::{name, title};

/// A change with what the page says about its note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PastChange {
    pub past: Past,
    pub title: String,
    /// Nothing for a note that is not a memory.
    pub kind: Option<Kind>,
}

/// What an agent did in one go, newest first.
pub(super) struct Run<'a> {
    /// Nothing for a change by an older version, which stands alone.
    pub id: Option<RunId>,
    pub changes: Vec<&'a PastChange>,
}

impl PastChange {
    /// Parses the note, so it does not belong on the thread of the window.
    pub fn new(past: Past) -> Self {
        let note = &past.change.note;
        let text = note.after.as_deref().or(note.before.as_deref());
        let text = text.unwrap_or_default().trim_start_matches('\u{feff}');
        let memory = note.memory.and_then(|_| MemoryNote::read(text).ok());
        Self {
            title: match &memory {
                Some(memory) => title(memory, &note.path),
                None => name(&note.path).to_owned(),
            },
            kind: memory.map(|memory| memory.kind),
            past,
        }
    }

    pub fn is_undone(&self) -> bool {
        matches!(self.past.state, PastState::Undone { .. })
    }

    pub fn detail(&self) -> Text {
        match self.past.state {
            PastState::Undone { .. } => return tr!("Undone"),
            PastState::ChangedSince => return tr!("The note changed since"),
            PastState::CanBeUndone => {}
        }
        let change = &self.past.change;
        match change.action {
            Action::Create => tr!("New memory"),
            Action::Supersede => tr!("New memory, in place of another"),
            Action::Update => tr!("Changed memory"),
            Action::Retire => tr!("No longer true"),
            Action::KeepOne => tr!("Kept in place of another"),
            Action::KeepBoth => tr!("True, and so is another"),
            Action::AcceptSuggestion(_) if change.note.before.is_none() => {
                tr!("New note that you accepted")
            }
            Action::AcceptSuggestion(_) => tr!("Suggestion that you accepted"),
            Action::Undo(_) => tr!("Undone"),
        }
    }
}

impl<'a> Run<'a> {
    pub fn all(history: &'a [PastChange]) -> Vec<Self> {
        let mut runs: Vec<Self> = Vec::new();
        let mut places = HashMap::new();
        for change in history {
            let id = change.past.change.run;
            let known = id.and_then(|id| places.get(&id).copied());
            match known.and_then(|place: usize| runs.get_mut(place)) {
                Some(run) => run.changes.push(change),
                None => {
                    if let Some(id) = id {
                        places.insert(id, runs.len());
                    }
                    runs.push(Self {
                        id,
                        changes: vec![change],
                    });
                }
            }
        }
        runs
    }

    pub fn agent(&self) -> Option<&'a AgentName> {
        self.changes.first()?.past.change.agent.as_ref()
    }

    pub fn time(&self) -> Option<Timestamp> {
        Some(self.changes.first()?.past.change.time)
    }

    pub fn left(&self) -> impl Iterator<Item = &'a PastChange> {
        let changes = self.changes.iter().copied();
        changes.filter(|change| !change.is_undone())
    }

    /// Whether taking all of it back does more than taking back one change.
    pub fn can_be_undone(&self) -> bool {
        let mut left = self.left();
        self.id.is_some()
            && self.left().count() > 1
            && left.any(|change| change.past.state == PastState::CanBeUndone)
    }

    pub fn left_notes(&self) -> impl Iterator<Item = &'a NoteChange> {
        self.left().flat_map(|change| change.past.change.notes())
    }

    pub fn left_names(&self) -> BTreeSet<&'a str> {
        let paths = self.left_notes().map(|note| &note.path);
        paths.map(|path: &VaultPath| name(path)).collect()
    }
}
