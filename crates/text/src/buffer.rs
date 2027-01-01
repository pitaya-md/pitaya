use crate::{
    change::{ChangeSet, EditError},
    history::{EditKind, History},
    selection::Selections,
    snapshot::{Snapshot, Version},
};
use std::{
    collections::VecDeque,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

const RETAINED_CHANGES: usize = 1024;

/// One applied change, with the text on both sides of it.
#[derive(Clone, Debug)]
pub struct Transaction {
    pub before: Snapshot,
    pub after: Snapshot,
    pub changes: ChangeSet,
    pub origin: Origin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Edit(EditKind),
    Undo,
    Redo,
    /// Someone else who edits the same text.
    Others,
}

/// The text of one document and its undo history. What changes it returns the change, or `None` when
/// the text stays as it is.
pub struct Buffer {
    snapshot: Snapshot,
    history: History,
    recent: VecDeque<ChangeSet>,
    line_ending: LineEnding,
    is_read_only: bool,
}

/// The break a new line gets. Existing breaks are never rewritten.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    fn detect(text: &str) -> Self {
        match text.find('\n') {
            Some(line_feed) if text[..line_feed].ends_with('\r') => Self::CrLf,
            _ => Self::Lf,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::CrLf => "\r\n",
        }
    }

    /// Rewrites every break in `text` to this one.
    pub fn normalize(self, text: &str) -> String {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        match self {
            Self::Lf => text,
            Self::CrLf => text.replace('\n', "\r\n"),
        }
    }
}

impl Buffer {
    pub fn new(text: &str) -> Self {
        Self {
            snapshot: Snapshot::new(text),
            history: History::default(),
            recent: VecDeque::new(),
            line_ending: LineEnding::detect(text),
            is_read_only: false,
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.is_read_only
    }

    /// Whether only [`Buffer::reload`] changes the text, whoever else tries.
    pub fn set_read_only(&mut self, is_read_only: bool) {
        self.is_read_only = is_read_only;
    }

    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.clone()
    }

    pub fn line_ending(&self) -> LineEnding {
        self.line_ending
    }

    pub fn set_undo_grouping_interval(&mut self, interval: Duration) {
        self.history.set_grouping_interval(interval);
    }

    /// Edits without a selection of their own. Undoing them leaves a caret where the text changed.
    pub fn edit<I, T>(&mut self, edits: I, now: Instant) -> Result<Option<Transaction>, EditError>
    where
        I: IntoIterator<Item = (Range<usize>, T)>,
        T: Into<Arc<str>>,
    {
        let changes = ChangeSet::new(&self.snapshot, edits)?;
        let Some(first) = changes.edits().first() else {
            return Ok(None);
        };
        let selections = Selections::from(crate::Selection::caret(first.range.start));
        self.transact(
            changes,
            EditKind::Other,
            selections.clone(),
            selections,
            now,
        )
    }

    /// The same for the text of the file, which also shows in a read-only buffer.
    pub fn reload<I, T>(&mut self, edits: I, now: Instant) -> Result<Option<Transaction>, EditError>
    where
        I: IntoIterator<Item = (Range<usize>, T)>,
        T: Into<Arc<str>>,
    {
        let is_read_only = std::mem::take(&mut self.is_read_only);
        let edited = self.edit(edits, now);
        self.is_read_only = is_read_only;
        edited
    }

    /// Applies a change and records the selections that undo and redo restore.
    pub fn transact(
        &mut self,
        changes: ChangeSet,
        kind: EditKind,
        before: Selections,
        after: Selections,
        now: Instant,
    ) -> Result<Option<Transaction>, EditError> {
        self.check(&changes)?;
        if changes.is_empty() {
            return Ok(None);
        }
        let inverse = changes.invert(&self.snapshot);
        self.history.push(inverse, before, after, kind, now);
        Ok(Some(self.commit(changes, Origin::Edit(kind))))
    }

    /// Applies a change of the app that is no undo step of its own: undoing the step before it also
    /// takes it back, and what was undone can still be redone.
    pub fn amend(&mut self, changes: ChangeSet) -> Result<Option<Transaction>, EditError> {
        self.check(&changes)?;
        if changes.is_empty() {
            return Ok(None);
        }
        self.history.amend(&changes, changes.invert(&self.snapshot));
        Ok(Some(self.commit(changes, Origin::Edit(EditKind::Other))))
    }

    /// Applies what someone else changed in the same text, also in a read-only buffer. Undo and redo
    /// leave it alone.
    pub fn receive(&mut self, changes: ChangeSet) -> Result<Option<Transaction>, EditError> {
        let is_read_only = std::mem::take(&mut self.is_read_only);
        let checked = self.check(&changes);
        self.is_read_only = is_read_only;
        checked?;
        if changes.is_empty() {
            return Ok(None);
        }
        self.history.receive(&changes);
        Ok(Some(self.commit(changes, Origin::Others)))
    }

    /// Until [`Buffer::end_undo_group`], every edit undoes as one step. A group inside of another
    /// one belongs to that.
    pub fn start_undo_group(&mut self) {
        self.history.start_group();
    }

    pub fn end_undo_group(&mut self) {
        self.history.end_group();
    }

    pub fn can_undo(&self) -> bool {
        !self.is_read_only && self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        !self.is_read_only && self.history.can_redo()
    }

    /// Reverts the last undo step. Also returns the selections from before it.
    pub fn undo(&mut self, now: Instant) -> Option<(Transaction, Selections)> {
        if self.is_read_only {
            return None;
        }
        let step = self.history.pop_undo()?;
        let changes = step.changes.clone();
        let inverse = changes.invert(&self.snapshot);
        let selections = self.history.push_redo(step, inverse, now);
        Some((self.commit(changes, Origin::Undo), selections))
    }

    /// Reapplies the last undone step. Also returns the selections from after it.
    pub fn redo(&mut self, now: Instant) -> Option<(Transaction, Selections)> {
        if self.is_read_only {
            return None;
        }
        let step = self.history.pop_redo()?;
        let changes = step.changes.clone();
        let inverse = changes.invert(&self.snapshot);
        let selections = self.history.push_undo(step, inverse, now);
        Some((self.commit(changes, Origin::Redo), selections))
    }

    /// The change that leads from `older` to the current text. When `older` is too old to
    /// reconstruct the edits, the result replaces the whole text.
    pub fn changes_since(&self, older: &Snapshot) -> ChangeSet {
        let behind = self.snapshot.version().0 - older.version().0;
        let Some(skipped) = (self.recent.len() as u64).checked_sub(behind) else {
            return ChangeSet::replace_all(older.len(), self.snapshot.to_string());
        };
        self.recent
            .iter()
            .skip(skipped as usize)
            .cloned()
            .reduce(|composed, next| composed.compose(&next))
            .unwrap_or_else(|| ChangeSet::empty(older.len()))
    }

    pub fn is_current(&self, version: Version) -> bool {
        self.snapshot.version() == version
    }

    fn check(&self, changes: &ChangeSet) -> Result<(), EditError> {
        if changes.base_len() != self.snapshot.len() {
            return Err(EditError::WrongBase {
                expected: changes.base_len(),
                actual: self.snapshot.len(),
            });
        }
        for edit in changes.edits() {
            self.snapshot.check_range(&edit.range)?;
        }
        if self.is_read_only && !changes.is_empty() {
            return Err(EditError::ReadOnly);
        }
        Ok(())
    }

    fn commit(&mut self, changes: ChangeSet, origin: Origin) -> Transaction {
        let after = self.snapshot.apply(&changes);
        let before = std::mem::replace(&mut self.snapshot, after.clone());
        if self.recent.len() == RETAINED_CHANGES {
            self.recent.pop_front();
        }
        self.recent.push_back(changes.clone());
        Transaction {
            before,
            after,
            changes,
            origin,
        }
    }
}
