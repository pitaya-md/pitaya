use serde::{Deserialize, Serialize};
use vault::{FileName, Vault, VaultPath};

use crate::update::moved;

/// One file or folder that gets another path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub from: VaultPath,
    pub to: VaultPath,
}

/// What moves in one rename, one after the other. There is always at least one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moves {
    pub(crate) first: Move,
    pub(crate) then: Vec<Move>,
}

/// The note that has the name of its folder.
fn folder_note(folder: &VaultPath, name: &str) -> Option<VaultPath> {
    Some(folder.join(&FileName::parse(&format!("{name}.md")).ok()?))
}

impl Moves {
    pub fn one(from: VaultPath, to: VaultPath) -> Self {
        Self {
            first: Move { from, to },
            then: Vec::new(),
        }
    }

    /// Renames or moves a file or folder. The folder note goes on having the name of its folder,
    /// unless another note there has it already.
    pub fn new(from: VaultPath, to: VaultPath, files: &vault::Snapshot) -> Self {
        let note = || {
            let is_folder = files.entry(&from)?.is_folder();
            let has_other_name = is_folder && from.name() != to.name();
            let note = folder_note(&from, from.name()).filter(|_| has_other_name)?;
            files.entry(&note)?;
            let target = folder_note(&from, to.name())?;
            let is_free = files
                .entry(&target)
                .is_none_or(|entry| *entry.path() == note);
            is_free.then_some(Move {
                from: folder_note(&to, from.name())?,
                to: folder_note(&to, to.name())?,
            })
        };
        let then = note().into_iter().collect();
        Self {
            first: Move { from, to },
            then,
        }
    }

    /// Joins moves into one that is done as a whole. `None` without any.
    pub fn all(moves: impl IntoIterator<Item = Self>) -> Option<Self> {
        let mut steps = moves
            .into_iter()
            .flat_map(|Self { first, then }| std::iter::once(first).chain(then));
        Some(Self {
            first: steps.next()?,
            then: steps.collect(),
        })
    }

    /// What takes these moves back.
    pub fn reversed(&self) -> Self {
        let back = |step: &Move| Move {
            from: step.to.clone(),
            to: step.from.clone(),
        };
        let Some((last, others)) = self.then.split_last() else {
            return Self {
                first: back(&self.first),
                then: Vec::new(),
            };
        };
        Self {
            first: back(last),
            then: others.iter().rev().chain([&self.first]).map(back).collect(),
        }
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Move> {
        std::iter::once(&self.first).chain(&self.then)
    }

    /// Where a file is after the moves.
    pub fn target(&self, path: &VaultPath) -> VaultPath {
        self.iter().fold(path.clone(), |path, step| {
            moved(&path, &step.from, &step.to).unwrap_or(path)
        })
    }

    /// Does all of them, or none when one fails.
    pub fn apply(&self, vault: &Vault) -> Result<(), vault::Error> {
        let mut done: Vec<&Move> = Vec::new();
        for step in self.iter() {
            if let Err(error) = vault.rename(&step.from, &step.to) {
                for step in done.into_iter().rev() {
                    if let Err(error) = vault.rename(&step.to, &step.from) {
                        log::error!("{} did not go back: {error}", step.to);
                    }
                }
                return Err(error);
            }
            done.push(step);
        }
        Ok(())
    }
}
