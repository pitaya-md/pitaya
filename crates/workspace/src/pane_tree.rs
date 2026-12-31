use std::sync::Arc;

use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PaneId(pub Arc<str>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitDirection {
    /// Side by side.
    Horizontal,
    /// One above the other.
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitSide {
    Before,
    After,
}

/// How the panes of a window share its space. `.pitaya/workspace.json` holds it in this form.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PaneTree {
    Leaf {
        id: PaneId,
    },
    Split {
        id: Arc<str>,
        direction: SplitDirection,
        children: Vec<PaneTree>,
        /// Percentages, one for each child.
        sizes: Vec<f32>,
    },
}

const SMALLEST_SIZE: f32 = 10.;

impl PaneTree {
    pub fn new(pane: PaneId) -> Self {
        Self::Leaf { id: pane }
    }

    /// The panes from left to right and top to bottom.
    pub fn panes(&self) -> Vec<&PaneId> {
        match self {
            Self::Leaf { id } => vec![id],
            Self::Split { children, .. } => children.iter().flat_map(Self::panes).collect(),
        }
    }

    /// The panes at the top edge, from left to right.
    pub fn top_panes(&self) -> Vec<&PaneId> {
        match self {
            Self::Leaf { id } => vec![id],
            Self::Split {
                direction: SplitDirection::Horizontal,
                children,
                ..
            } => children.iter().flat_map(Self::top_panes).collect(),
            Self::Split { children, .. } => {
                children.first().map(Self::top_panes).unwrap_or_default()
            }
        }
    }

    pub fn contains(&self, pane: &PaneId) -> bool {
        self.panes().contains(&pane)
    }

    /// How much of the width and of the height of the window a pane has, from 0 to 1.
    pub fn share_of(&self, pane: &PaneId) -> Option<(f32, f32)> {
        match self {
            Self::Leaf { id } => (id == pane).then_some((1., 1.)),
            Self::Split {
                direction,
                children,
                sizes,
                ..
            } => children.iter().zip(sizes).find_map(|(child, size)| {
                let (width, height) = child.share_of(pane)?;
                Some(match direction {
                    SplitDirection::Horizontal => (width * size / 100., height),
                    SplitDirection::Vertical => (width, height * size / 100.),
                })
            }),
        }
    }

    /// Gives `new` half of the space of `target`.
    pub fn split(
        &mut self,
        target: &PaneId,
        new: PaneId,
        direction: SplitDirection,
        side: SplitSide,
    ) {
        let position = |index| match side {
            SplitSide::Before => index,
            SplitSide::After => index + 1,
        };
        match self {
            Self::Leaf { id } if id == target => {
                let split_id = format!("split-{}", new.0).into();
                let mut children = vec![Self::new(id.clone())];
                children.insert(position(0), Self::new(new));
                *self = Self::Split {
                    id: split_id,
                    direction,
                    children,
                    sizes: vec![50., 50.],
                };
            }
            Self::Leaf { .. } => {}
            Self::Split {
                direction: own,
                children,
                sizes,
                ..
            } => {
                let is_target = |child: &Self| matches!(child, Self::Leaf { id } if id == target);
                let Some(index) = children.iter().position(is_target) else {
                    for child in children {
                        child.split(target, new.clone(), direction, side);
                    }
                    return;
                };
                if *own == direction {
                    sizes[index] /= 2.;
                    sizes.insert(index, sizes[index]);
                    children.insert(position(index), Self::new(new));
                } else {
                    children[index].split(target, new, direction, side);
                }
            }
        }
    }

    /// Removes a pane and gives its space to its neighbors. The last pane always stays.
    pub fn remove(&mut self, pane: &PaneId) {
        let Self::Split {
            children, sizes, ..
        } = self
        else {
            return;
        };
        let is_removed = |child: &Self| matches!(child, Self::Leaf { id } if id == pane);
        if let Some(index) = children.iter().position(is_removed) {
            children.remove(index);
            sizes.remove(index);
        } else {
            for child in children.iter_mut() {
                child.remove(pane);
            }
        }
        self.tidy();
    }

    /// Moves the border after the child at `index` of a split, by a percentage of its space.
    pub fn resize(&mut self, split: &str, index: usize, delta: f32) {
        let Self::Split {
            id,
            children,
            sizes,
            ..
        } = self
        else {
            return;
        };
        if **id != *split {
            for child in children {
                child.resize(split, index, delta);
            }
            return;
        }
        let Some([before, after]) = sizes.get_mut(index..index + 2) else {
            return;
        };
        let lowest = SMALLEST_SIZE.min(*before) - *before;
        let highest = *after - SMALLEST_SIZE.min(*after);
        let delta = delta.clamp(lowest, highest);
        *before += delta;
        *after -= delta;
    }

    /// Makes a tree from a file usable: only `known` panes, each once, and sizes that fit.
    pub fn validated(mut self, known: &FxHashSet<PaneId>) -> Option<Self> {
        let mut seen = FxHashSet::default();
        self.keep(&mut |pane| known.contains(pane) && seen.insert(pane.clone()));
        self.tidy();
        match &self {
            Self::Split { children, .. } if children.is_empty() => None,
            Self::Leaf { id } if !known.contains(id) => None,
            _ => Some(self),
        }
    }

    fn keep(&mut self, test: &mut impl FnMut(&PaneId) -> bool) {
        let Self::Split {
            children, sizes, ..
        } = self
        else {
            return;
        };
        sizes.resize(children.len(), 100. / children.len().max(1) as f32);
        let mut kept = Vec::with_capacity(children.len());
        for (mut child, size) in children.drain(..).zip(sizes.drain(..)) {
            child.keep(test);
            let is_kept = match &child {
                Self::Leaf { id } => test(id),
                Self::Split { children, .. } => !children.is_empty(),
            };
            if is_kept {
                kept.push((child, size));
            }
        }
        (*children, *sizes) = kept.into_iter().unzip();
    }

    fn tidy(&mut self) {
        let Self::Split {
            children, sizes, ..
        } = self
        else {
            return;
        };
        for child in children.iter_mut() {
            child.tidy();
        }
        if children.len() == 1 {
            *self = children.remove(0);
            return;
        }
        let is_usable = |size: &f32| size.is_finite() && *size > 0.;
        if !sizes.iter().all(is_usable) {
            sizes.fill(1.);
        }
        let total: f32 = sizes.iter().sum();
        for size in sizes {
            *size *= 100. / total;
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn pane(number: usize) -> PaneId {
        PaneId(number.to_string().into())
    }

    fn check(tree: &PaneTree) {
        let PaneTree::Split {
            children, sizes, ..
        } = tree
        else {
            return;
        };
        assert!(children.len() > 1);
        assert_eq!(children.len(), sizes.len());
        assert!((sizes.iter().sum::<f32>() - 100.).abs() < 0.1);
        assert!(sizes.iter().all(|size| *size > 0.));
        children.iter().for_each(check);
    }

    #[test]
    fn a_damaged_tree_keeps_what_is_usable() {
        let json = r#"{"type":"split","id":"s","direction":"horizontal","sizes":[-3],"children":[
            {"type":"leaf","id":"0"},{"type":"leaf","id":"0"},{"type":"leaf","id":"gone"},
            {"type":"split","id":"t","direction":"vertical","sizes":[],"children":[]},
            {"type":"leaf","id":"1"}]}"#;
        let tree: PaneTree = serde_json::from_str(json).unwrap();
        let known = FxHashSet::from_iter([pane(0), pane(1)]);
        let tree = tree.validated(&known).unwrap();
        assert_eq!(tree.panes(), [&pane(0), &pane(1)]);
        check(&tree);
    }
}
