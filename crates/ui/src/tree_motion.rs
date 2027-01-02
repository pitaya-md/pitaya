use std::sync::Arc;
use std::time::Duration;

use gpui::{Pixels, SharedString};

use crate::TreeNode;

const DURATION: Duration = Duration::from_millis(180);

/// What a node holds, on its way into sight or out of it.
///
/// The tree already has its new rows. Only the ones that the user can see are drawn on the way, so
/// the size of a folder does not matter.
pub(crate) struct Motion {
    id: SharedString,
    /// The row of the node.
    pub(crate) index: usize,
    is_opening: bool,
    held: Held,
    /// How much was in sight at the start, from 0 to 1.
    from: f32,
    elapsed: Duration,
}

enum Held {
    /// This many rows of the tree, after the node.
    Rows(usize),
    /// Rows that the tree no longer has.
    Gone(Arc<[TreeNode]>),
}

/// What is at a height below the row of the node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Below {
    Row(usize),
    Gone,
}

impl Motion {
    /// `None` when `new` does not show or hide what the node `id` holds.
    pub(crate) fn between(
        id: &SharedString,
        old: &[TreeNode],
        new: &[TreeNode],
        before: Option<&Self>,
    ) -> Option<Self> {
        let place = |nodes: &[TreeNode]| nodes.iter().position(|node| node.id == *id);
        let (was, index) = (place(old)?, place(new)?);
        let is_opening = new[index].is_expanded?;
        if old[was].is_expanded? == is_opening {
            return None;
        }
        let held = if is_opening {
            Held::Rows(held_by(new, index).len())
        } else {
            Held::Gone(held_by(old, was).into())
        };
        let before = before.filter(|before| before.id == *id);
        let closed = if is_opening { 0.0 } else { 1.0 };
        let motion = Self {
            id: id.clone(),
            index,
            is_opening,
            held,
            from: before.map_or(closed, Self::shown),
            elapsed: Duration::ZERO,
        };
        (motion.count() > 0).then_some(motion)
    }

    /// Whether there is still a way to go after `elapsed` since the start.
    pub(crate) fn advance(&mut self, elapsed: Duration) -> bool {
        self.elapsed = elapsed;
        elapsed < DURATION
    }

    /// How much of what the node holds is in sight, from 0 to 1.
    pub(crate) fn shown(&self) -> f32 {
        let time = (self.elapsed.as_secs_f32() / DURATION.as_secs_f32()).min(1.0);
        let eased = 1.0 - (1.0 - time).powi(3);
        let to = if self.is_opening { 1.0 } else { 0.0 };
        self.from + (to - self.from) * eased
    }

    /// The rows that the node holds and the tree no longer has.
    pub(crate) fn gone(&self) -> &[TreeNode] {
        match &self.held {
            Held::Rows(_) => &[],
            Held::Gone(nodes) => nodes,
        }
    }

    fn count(&self) -> usize {
        match &self.held {
            Held::Rows(count) => *count,
            Held::Gone(nodes) => nodes.len(),
        }
    }

    /// How many of the held rows are drawn when `visible` fit in the tree.
    pub(crate) fn drawn(&self, visible: usize) -> usize {
        self.count().min(visible)
    }

    /// The first row after the ones that the node holds.
    pub(crate) fn next(&self) -> usize {
        self.index
            + 1
            + match &self.held {
                Held::Rows(count) => *count,
                Held::Gone(_) => 0,
            }
    }

    /// The height between the row of the node and the next one that it does not hold.
    pub(crate) fn height(&self, visible: usize, row: Pixels) -> Pixels {
        row * self.drawn(visible) * self.shown()
    }

    /// What is `distance` below the row of the node.
    pub(crate) fn below(&self, distance: Pixels, visible: usize, row: Pixels) -> Below {
        let height = self.height(visible, row);
        if distance >= height {
            return Below::Row(self.next() + ((distance - height) / row) as usize);
        }
        match &self.held {
            Held::Rows(_) => Below::Row(self.index + 1 + (distance / row) as usize),
            Held::Gone(_) => Below::Gone,
        }
    }
}

/// What a node holds, among the rows after it.
pub(crate) fn held_by(nodes: &[TreeNode], index: usize) -> &[TreeNode] {
    let depth = nodes[index].depth;
    let rest = &nodes[index + 1..];
    let end = rest.iter().position(|node| node.depth <= depth);
    &rest[..end.unwrap_or(rest.len())]
}
