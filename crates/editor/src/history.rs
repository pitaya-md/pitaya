use crate::{change::ChangeSet, selection::Selections};
use std::time::{Duration, Instant};

/// What produced an edit. Consecutive edits of the same grouping kind undo together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKind {
    Typing,
    Deleting,
    /// Always its own undo step, unless an explicit group is open.
    Other,
}

struct Group {
    inverses: Vec<ChangeSet>,
    /// What others changed after the last of these edits. Undoing them must not take that back.
    received: Option<ChangeSet>,
    before: Selections,
    after: Selections,
    kind: EditKind,
    last_edit_at: Instant,
}

/// Undone or redone changes, with the selections to restore.
pub(crate) struct Step {
    pub changes: ChangeSet,
    before: Selections,
    after: Selections,
}

pub(crate) struct History {
    undo: Vec<Group>,
    redo: Vec<Group>,
    grouping_interval: Duration,
    explicit_group: ExplicitGroup,
    /// How many explicit groups are open inside of each other.
    depth: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExplicitGroup {
    Closed,
    Empty,
    HasEdits,
}

impl Default for History {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            grouping_interval: Duration::from_millis(500),
            explicit_group: ExplicitGroup::Closed,
            depth: 0,
        }
    }
}

impl History {
    pub fn set_grouping_interval(&mut self, interval: Duration) {
        self.grouping_interval = interval;
    }

    pub fn start_group(&mut self) {
        self.depth += 1;
        if self.explicit_group == ExplicitGroup::Closed {
            self.explicit_group = ExplicitGroup::Empty;
        }
    }

    pub fn end_group(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        if self.depth == 0 {
            self.explicit_group = ExplicitGroup::Closed;
        }
    }

    fn end_all_groups(&mut self) {
        self.depth = 0;
        self.explicit_group = ExplicitGroup::Closed;
    }

    pub fn push(
        &mut self,
        inverse: ChangeSet,
        before: Selections,
        after: Selections,
        kind: EditKind,
        now: Instant,
    ) {
        self.redo.clear();
        settle_last(&mut self.undo);
        let continues = match self.explicit_group {
            ExplicitGroup::HasEdits => true,
            ExplicitGroup::Empty => false,
            ExplicitGroup::Closed => self.undo.last().is_some_and(|group| {
                kind != EditKind::Other
                    && group.kind == kind
                    && group.after == before
                    && now.duration_since(group.last_edit_at) < self.grouping_interval
            }),
        };
        let kind = if self.explicit_group == ExplicitGroup::Closed {
            kind
        } else {
            self.explicit_group = ExplicitGroup::HasEdits;
            EditKind::Other
        };
        match self.undo.last_mut() {
            Some(group) if continues => {
                group.inverses.push(inverse);
                group.after = after;
                group.last_edit_at = now;
            }
            _ => self.undo.push(Group {
                inverses: vec![inverse],
                received: None,
                before,
                after,
                kind,
                last_edit_at: now,
            }),
        }
    }

    /// Adds a change to the steps on both sides of it, so that each of them also takes it back.
    pub fn amend(&mut self, changes: &ChangeSet, inverse: ChangeSet) {
        settle_last(&mut self.undo);
        settle_last(&mut self.redo);
        if let Some(group) = self.undo.last_mut() {
            group.inverses.push(inverse.clone());
            group.after = group.after.map(changes);
        }
        if let Some(group) = self.redo.last_mut() {
            group.inverses.push(inverse);
            group.before = group.before.map(changes);
        }
    }

    /// Lets the steps on both sides apply to a text that someone else changed.
    pub fn receive(&mut self, changes: &ChangeSet) {
        for steps in [&mut self.undo, &mut self.redo] {
            if let Some(group) = steps.last_mut() {
                group.receive(changes.clone());
            }
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn pop_undo(&mut self) -> Option<Step> {
        self.end_all_groups();
        settle_last(&mut self.undo);
        self.undo.pop().and_then(Group::into_step)
    }

    pub fn pop_redo(&mut self) -> Option<Step> {
        self.end_all_groups();
        settle_last(&mut self.redo);
        self.redo.pop().and_then(Group::into_step)
    }

    /// Records that `step` was undone, so that `inverse` can redo it.
    pub fn push_redo(&mut self, step: Step, inverse: ChangeSet, now: Instant) -> Selections {
        let restored = step.before.clone();
        self.redo.push(step.into_group(inverse, now));
        restored
    }

    /// Records that `step` was redone, so that `inverse` can undo it again.
    pub fn push_undo(&mut self, step: Step, inverse: ChangeSet, now: Instant) -> Selections {
        let restored = step.after.clone();
        self.undo.push(step.into_group(inverse, now));
        restored
    }
}

/// Makes the last step fit the text as it is now, and hands on what the one before it needs for that.
fn settle_last(steps: &mut [Group]) {
    let Some((last, rest)) = steps.split_last_mut() else {
        return;
    };
    if let Some(received) = last.settle()
        && let Some(before) = rest.last_mut()
    {
        before.receive(received);
    }
}

impl Group {
    fn changes(&self) -> Option<ChangeSet> {
        let mut inverses = self.inverses.iter().rev();
        let last = inverses.next()?.clone();
        Some(inverses.fold(last, |composed, inverse| composed.compose(inverse)))
    }

    fn receive(&mut self, changes: ChangeSet) {
        self.received = Some(match self.received.take() {
            Some(received) => received.compose(&changes),
            None => changes,
        });
    }

    /// Returns what others changed, for the text without the edits of this group.
    fn settle(&mut self) -> Option<ChangeSet> {
        let received = self.received.take()?;
        let changes = self.changes()?;
        let before = received.after(&changes, true);
        self.after = self.after.map(&received);
        self.before = self.before.map(&before);
        self.inverses = vec![changes.after(&received, false)];
        Some(before)
    }

    fn into_step(self) -> Option<Step> {
        Some(Step {
            changes: self.changes()?,
            before: self.before,
            after: self.after,
        })
    }
}

impl Step {
    fn into_group(self, inverse: ChangeSet, now: Instant) -> Group {
        Group {
            inverses: vec![inverse],
            received: None,
            before: self.before,
            after: self.after,
            kind: EditKind::Other,
            last_edit_at: now,
        }
    }
}
