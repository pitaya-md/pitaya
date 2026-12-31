use std::collections::{BTreeSet, HashMap, HashSet};

use jiff::Timestamp;
use vault::{Error, Revision, Saved, VaultPath};

use super::{
    Action, Change, ChangeId, NoteChange, Result, RunId, Store, StoreError,
    session::{MemoryFile, Session},
    text::{set_reviewed, text_of, with_properties},
};
use crate::{MemoryId, MemoryNote};

/// A memory that an agent wrote or changed and that no person has accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreviewed {
    pub path: VaultPath,
    /// Give it back to accept exactly this text.
    pub revision: Revision,
    pub text: String,
    pub memory: MemoryNote,
    /// What agents did since the last review, oldest first. A change that superseded memories is
    /// also listed with each of them.
    pub changes: Vec<Change>,
}

/// A memory as it is in its note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub path: VaultPath,
    pub text: String,
    pub memory: MemoryNote,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Past {
    pub change: Change,
    pub state: PastState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PastState {
    /// Every note still has the text that the change left. A person may have accepted it.
    CanBeUndone,
    Undone {
        at: Timestamp,
    },
    /// A person or another change altered a note since.
    ChangedSince,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[must_use]
pub struct UndoneRun {
    /// Newest first.
    pub changes: Vec<ChangeId>,
    /// The notes that keep something of the run, because they changed since.
    pub kept: BTreeSet<VaultPath>,
}

/// What taking a change back would do now.
enum Reversal {
    Done,
    Possible(Vec<NoteChange>),
    Impossible(Vec<Divergence>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Undone {
    /// Every note has the text from before the change.
    Restored,
    /// These notes do not have the text that the change left. Nothing was written.
    Changed(Vec<Divergence>),
}

/// A note that is not as expected. Nothing stands for no file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    pub path: VaultPath,
    pub current: Option<String>,
    /// The text that was not written.
    pub wanted: Option<String>,
}

impl Store {
    pub fn unreviewed(&self) -> Result<Vec<Unreviewed>> {
        let session = Session::begin(&self.vault)?;
        let memories: Vec<_> = session
            .memories()?
            .into_iter()
            .filter(|memory| !memory.note.is_reviewed)
            .collect();
        let ids = memories.iter().map(|memory| memory.note.id).collect();
        let changes = changes_since_review(&session, ids)?;
        Ok(memories
            .into_iter()
            .map(|memory| Unreviewed {
                revision: Revision::of(memory.file.as_bytes()),
                text: text_of(&memory.file).to_owned(),
                changes: changes.get(&memory.note.id).cloned().unwrap_or_default(),
                memory: memory.note,
                path: memory.path,
            })
            .collect())
    }

    /// Every memory of the vault, also those that are no longer true.
    pub fn memories(&self) -> Result<Vec<Stored>> {
        let memories = Session::begin(&self.vault)?.memories()?.into_iter();
        let memories = memories.map(|memory| Stored {
            text: text_of(&memory.file).to_owned(),
            path: memory.path,
            memory: memory.note,
        });
        Ok(memories.collect())
    }

    /// The latest changes by agents and what the person decided about two memories, newest first. An undo shows in the state of what it took back.
    pub fn history(&self, count: usize) -> Result<Vec<Past>> {
        let session = Session::begin(&self.vault)?;
        session.refresh()?;
        let mut memories = None;
        let mut undone = HashMap::new();
        let mut past = Vec::new();
        for id in session.change_ids()?.into_iter().rev() {
            if past.len() == count {
                break;
            }
            let Some(change) = session.change(id)? else {
                continue;
            };
            if let Action::Undo(id) = change.action {
                undone.insert(id, change.time);
                continue;
            }
            let state = match undone.get(&id) {
                Some(at) => PastState::Undone { at: *at },
                None => match reversal(&session, &change, &mut memories)? {
                    Reversal::Possible(_) => PastState::CanBeUndone,
                    Reversal::Done | Reversal::Impossible(_) => PastState::ChangedSince,
                },
            };
            past.push(Past { change, state });
        }
        Ok(past)
    }

    /// Marks a memory as reviewed, together with the memories it superseded. Fails with a conflict
    /// when the note is no longer the one that the person saw.
    pub fn accept(&self, path: &VaultPath, seen: Revision) -> Result<Saved> {
        self.accept_as(path, seen, None)
    }

    /// Like [`Store::accept`], with the whole text of the note as the person corrected it.
    pub fn accept_with_edits(&self, path: &VaultPath, seen: Revision, text: &str) -> Result<Saved> {
        self.accept_as(path, seen, Some(text))
    }

    fn accept_as(&self, path: &VaultPath, seen: Revision, text: Option<&str>) -> Result<Saved> {
        let session = Session::begin(&self.vault)?;
        let file = session
            .read(path)?
            .ok_or_else(|| Error::NotFound(path.clone()))?;
        let memory = MemoryNote::read(text_of(&file)).ok().map(|note| note.id);
        let changes = match memory {
            Some(id) => changes_since_review(&session, HashSet::from([id]))?.remove(&id),
            None => None,
        };
        let saved = match text {
            Some(text) => {
                let text = with_properties(text, &[set_reviewed()])?;
                self.vault.edit(path, seen, &text)?
            }
            None => {
                let accepted = with_properties(&file, &[set_reviewed()])?;
                self.vault.replace(path, seen, accepted.as_bytes())?
            }
        };
        let own_changes = changes
            .iter()
            .flatten()
            .filter(|change| change.note.memory == memory);
        for note in own_changes.flat_map(|change| &change.others) {
            accept_superseded(&session, note)?;
        }
        Ok(saved)
    }

    /// Takes a change back, for all of its notes or for none. A created memory goes to the trash.
    pub fn undo(&self, id: ChangeId) -> Result<Undone> {
        let session = Session::begin(&self.vault)?;
        let change = session.change(id)?.ok_or(if id.is_old() {
            StoreError::NoLongerKept(id)
        } else {
            StoreError::UnknownChange(id)
        })?;
        if matches!(change.action, Action::Undo(_)) {
            return Err(StoreError::IsAnUndo(id));
        }
        undo_change(&session, &change)
    }

    /// Takes back what an agent did in one go, from the newest change to the oldest, each one for all
    /// of its notes or for none. A change that cannot be undone also keeps the older ones of its notes.
    pub fn undo_run(&self, run: RunId) -> Result<UndoneRun> {
        let session = Session::begin(&self.vault)?;
        session.refresh()?;
        let mut undone = HashSet::new();
        let mut blocked: HashSet<VaultPath> = HashSet::new();
        let mut result = UndoneRun::default();
        for id in session.change_ids()?.into_iter().rev() {
            let Some(change) = session.change(id)? else {
                continue;
            };
            if let Action::Undo(id) = change.action {
                undone.insert(id);
                continue;
            }
            if change.run != Some(run) || undone.contains(&id) {
                continue;
            }
            let mut places = Vec::new();
            for note in change.notes() {
                let found = session.find(note)?;
                places.push(found.map_or_else(|| note.path.clone(), |(path, _)| path));
            }
            let is_blocked = places.iter().any(|path| blocked.contains(path));
            if !is_blocked && was_undone(undo_change(&session, &change))? {
                result.changes.push(id);
            } else {
                blocked.extend(places.iter().cloned());
                result.kept.extend(places);
            }
        }
        Ok(result)
    }
}

/// Another program or the rights of the person may stand in the way of one change, not of the others.
fn was_undone(result: Result<Undone>) -> Result<bool> {
    match result {
        Ok(undone) => Ok(undone == Undone::Restored),
        Err(StoreError::Vault(
            Error::Conflict { .. }
            | Error::NotFound(_)
            | Error::AlreadyExists(_)
            | Error::ReadOnly(_),
        )) => Ok(false),
        Err(error) => Err(error),
    }
}

fn undo_change(session: &Session, change: &Change) -> Result<Undone> {
    let reversed = match reversal(session, change, &mut None)? {
        Reversal::Done => return Ok(Undone::Restored),
        Reversal::Impossible(divergences) => return Ok(Undone::Changed(divergences)),
        Reversal::Possible(reversed) => reversed,
    };
    let mut notes = reversed.into_iter();
    if let Some(note) = notes.next() {
        session.commit(&Change {
            id: ChangeId::generate(),
            time: Timestamp::now(),
            agent: None,
            run: None,
            action: Action::Undo(change.id),
            note,
            others: notes.collect(),
        })?;
    }
    Ok(Undone::Restored)
}

fn reversal(
    session: &Session,
    change: &Change,
    memories: &mut Option<Vec<MemoryFile>>,
) -> Result<Reversal> {
    let mut reversed = Vec::new();
    let mut divergences = Vec::new();
    let mut is_undone = true;
    for note in change.notes() {
        let (path, current) = match session.find_among(note, memories)? {
            Some((path, file)) => (path, Some(file)),
            None => (note.path.clone(), None),
        };
        is_undone &= current == note.before;
        if current == note.after || was_only_accepted(note, current.as_deref()) {
            reversed.push(NoteChange {
                memory: note.memory,
                path,
                before: current,
                after: note.before.clone(),
            });
        } else {
            divergences.push(Divergence {
                path,
                current,
                wanted: note.before.clone(),
            });
        }
    }
    Ok(match (is_undone, divergences.is_empty()) {
        (true, _) => Reversal::Done,
        (false, true) => Reversal::Possible(reversed),
        (false, false) => Reversal::Impossible(divergences),
    })
}

/// The person accepted what the change left, which takes the mark for the review out of the note.
fn was_only_accepted(note: &NoteChange, current: Option<&str>) -> bool {
    let (Some(_), Some(after), Some(current)) = (note.memory, &note.after, current) else {
        return false;
    };
    with_properties(after, &[set_reviewed()]).is_ok_and(|accepted| accepted == current)
}

/// A memory with older changes of its own, or a newer text, stays in the review.
pub(super) fn accept_superseded(session: &Session, note: &NoteChange) -> Result<()> {
    let Some((path, file)) = session.find(note)? else {
        return Ok(());
    };
    if Some(&file) != note.after.as_ref() || !was_reviewed(note) {
        return Ok(());
    }
    let accepted = with_properties(&file, &[set_reviewed()])?;
    let base = Revision::of(file.as_bytes());
    match session.vault.replace(&path, base, accepted.as_bytes()) {
        Err(Error::Conflict { .. } | Error::NotFound(_)) => Ok(()),
        saved => {
            saved?;
            Ok(())
        }
    }
}

/// Walks from the newest change back to the one that each memory was last reviewed before.
pub(super) fn changes_since_review(
    session: &Session,
    mut memories: HashSet<MemoryId>,
) -> Result<HashMap<MemoryId, Vec<Change>>> {
    let mut found: HashMap<MemoryId, Vec<Change>> = HashMap::new();
    let mut undone = HashSet::new();
    for id in session.change_ids()?.into_iter().rev() {
        if memories.is_empty() {
            break;
        }
        if undone.contains(&id) {
            continue;
        }
        let Some(change) = session.change(id)? else {
            continue;
        };
        if let Action::Undo(id) = change.action {
            undone.insert(id);
            continue;
        }
        for note in change.notes() {
            if let Some(memory) = note.memory
                && memories.contains(&memory)
            {
                found.entry(memory).or_default().push(change.clone());
                if was_reviewed(note) {
                    memories.remove(&memory);
                }
            }
        }
    }
    for changes in found.values_mut() {
        changes.reverse();
    }
    Ok(found)
}

fn was_reviewed(note: &NoteChange) -> bool {
    note.before.as_ref().is_none_or(|before| {
        MemoryNote::read(text_of(before)).is_ok_and(|memory| memory.is_reviewed)
    })
}
