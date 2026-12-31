use std::collections::HashSet;

use jiff::Timestamp;
use vault::{Error, Revision, VaultPath};

use super::{
    Action, Change, ChangeId, Result, Store,
    review::{accept_superseded, changes_since_review},
    session::{MemoryFile, Session},
    text::{
        DISAGREES_WITH, SUPERSEDES, set_links, set_reviewed, set_status, text_of, with_properties,
    },
};
use crate::{
    MemoryNote, Status,
    link::{doubts, names},
};

/// Two active memories of which an agent could not tell which one is true.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doubt {
    /// The memory that says that it disagrees with the other.
    pub new: Disputed,
    pub old: Disputed,
}

/// One side of a doubt, as the person sees it when they decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disputed {
    pub path: VaultPath,
    pub revision: Revision,
    pub text: String,
    pub memory: MemoryNote,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    KeepNew,
    KeepOld,
    KeepBoth,
}

impl From<&MemoryFile> for Disputed {
    fn from(memory: &MemoryFile) -> Self {
        Self {
            path: memory.path.clone(),
            revision: Revision::of(memory.file.as_bytes()),
            text: text_of(&memory.file).to_owned(),
            memory: memory.note.clone(),
        }
    }
}

impl Store {
    /// What only the person can decide. A doubt ends by itself when one of its memories is gone or no
    /// longer true.
    pub fn doubts(&self) -> Result<Vec<Doubt>> {
        let memories = Session::begin(&self.vault)?.memories()?;
        let notes: Vec<_> = memories
            .iter()
            .map(|memory| (&memory.path, &memory.note))
            .collect();
        let doubts = doubts(&notes).into_iter().map(|(new, old)| Doubt {
            new: Disputed::from(&memories[new]),
            old: Disputed::from(&memories[old]),
        });
        Ok(doubts.collect())
    }

    /// Writes to both memories or to none. The person read both, so both count as reviewed. Fails with
    /// a conflict when one is no longer the one that the person saw.
    pub fn decide(&self, doubt: &Doubt, decision: Decision) -> Result<ChangeId> {
        let session = Session::begin(&self.vault)?;
        let (kept, other) = match decision {
            Decision::KeepNew | Decision::KeepBoth => (&doubt.new, &doubt.old),
            Decision::KeepOld => (&doubt.old, &doubt.new),
        };
        let is_superseded = decision != Decision::KeepBoth;
        let (kept, other) = (as_seen(&session, kept)?, as_seen(&session, other)?);

        let mut kept_changes = without_doubt(&kept.note, &other.path);
        kept_changes.push(set_reviewed());
        if is_superseded {
            let mut supersedes = kept.note.supersedes.clone();
            supersedes.retain(|link| !names(link, &other.path));
            supersedes.push(session.link(&other.path));
            kept_changes.push(set_links(SUPERSEDES, supersedes));
        }
        let mut other_changes = without_doubt(&other.note, &kept.path);
        other_changes.push(set_reviewed());
        if is_superseded {
            other_changes.push(set_status(Status::Superseded));
        }
        let kept_text = with_properties(&kept.file, &kept_changes)?;
        let other_text = with_properties(&other.file, &other_changes)?;

        let ids = HashSet::from([kept.note.id, other.note.id]);
        let reviewed = changes_since_review(&session, ids.clone())?;
        let change = Change {
            id: ChangeId::generate(),
            time: Timestamp::now(),
            agent: None,
            run: None,
            action: match is_superseded {
                true => Action::KeepOne,
                false => Action::KeepBoth,
            },
            note: kept.changed_to(kept_text),
            others: vec![other.changed_to(other_text)],
        };
        session.commit(&change)?;
        let superseded = reviewed
            .values()
            .flatten()
            .filter(|change| change.note.memory.is_some_and(|id| ids.contains(&id)))
            .flat_map(|change| &change.others);
        for note in superseded {
            accept_superseded(&session, note)?;
        }
        Ok(change.id)
    }
}

fn as_seen(session: &Session, seen: &Disputed) -> Result<MemoryFile> {
    let path = &seen.path;
    let file = session
        .read(path)?
        .ok_or_else(|| Error::NotFound(path.clone()))?;
    let current = Revision::of(file.as_bytes());
    if current != seen.revision {
        return Err(Error::Conflict {
            path: path.clone(),
            expected: seen.revision,
            current,
        }
        .into());
    }
    Ok(MemoryFile {
        path: path.clone(),
        file,
        note: seen.memory.clone(),
    })
}

/// Other doubts of the memory stay.
fn without_doubt(memory: &MemoryNote, other: &VaultPath) -> Vec<markdown::PropertyChange> {
    let is_about = |link: &String| names(link, other);
    if !memory.disagrees_with.iter().any(is_about) {
        return Vec::new();
    }
    let mut links = memory.disagrees_with.clone();
    links.retain(|link| !is_about(link));
    vec![set_links(DISAGREES_WITH, links)]
}
