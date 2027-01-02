use std::ops::Range;
use std::time::Duration;

use gpui::{App, SharedString, SpringConfig};
use rustc_hash::{FxHashMap, FxHashSet};

use crate::{Spring, TreeNode, spring};

pub(crate) const MOVE: SpringConfig = spring(0.34, 0.12);
const FADE: SpringConfig = spring(0.24, 0.);

/// Rows on their way to where they are now, after the user moved, renamed or deleted some.
///
/// Distances are in rows. Only rows in sight move, so the size of the tree does not matter.
#[derive(Default)]
pub(crate) struct Slides {
    /// How far below its place a row still is.
    distances: FxHashMap<SharedString, Spring>,
    /// How much of a new row shows, from 0 to 1.
    shares: FxHashMap<SharedString, Spring>,
    leaving: Vec<Leaving>,
}

/// A row that the tree no longer has.
pub(crate) struct Leaving {
    pub(crate) node: TreeNode,
    pub(crate) top: f32,
    share: Spring,
}

impl Leaving {
    pub(crate) fn share(&self) -> f32 {
        self.share.value().clamp(0., 1.)
    }
}

fn on_its_way(from: f32, to: f32, config: SpringConfig) -> Spring {
    let mut spring = Spring::at(from, config);
    spring.go_to(to);
    spring
}

impl Slides {
    /// Starts from where each row was, or still is.
    pub(crate) fn follow(&mut self, old: &[TreeNode], new: &[TreeNode], in_sight: &Range<usize>) {
        let is_same = |(old, new): (&TreeNode, &TreeNode)| old.id == new.id;
        if old.is_empty() || old.len() == new.len() && old.iter().zip(new).all(is_same) {
            return;
        }
        let before: FxHashMap<_, _> = old
            .iter()
            .enumerate()
            .map(|(index, node)| (&node.id, index))
            .collect();
        let most = in_sight.len() as f32;
        let sight = |count: usize| in_sight.start.min(count)..in_sight.end.min(count);
        for index in sight(new.len()) {
            let id = &new[index].id;
            match before.get(id) {
                Some(was) if *was != index => {
                    let way = *was as f32 - index as f32;
                    let way = way.clamp(-most, most);
                    match self.distances.get_mut(id) {
                        Some(distance) => distance.shift(way),
                        None => self.bring(id.clone(), way),
                    }
                }
                Some(_) => {}
                None => {
                    let leaving = self.leaving.iter().position(|row| row.node.id == *id);
                    let share = leaving.map_or(0., |row| self.leaving.swap_remove(row).share());
                    self.shares.insert(id.clone(), on_its_way(share, 1., FADE));
                }
            }
        }
        let after: FxHashSet<_> = new.iter().map(|node| &node.id).collect();
        for index in sight(old.len()) {
            let node = &old[index];
            if !after.contains(&node.id) {
                let share = on_its_way(self.share(&node.id), 0., FADE);
                let top = index as f32 + self.distance(&node.id);
                let node = node.clone();
                self.leaving.push(Leaving { node, top, share });
            }
        }
    }

    /// Lets a row come to its place from this far below.
    pub(crate) fn bring(&mut self, id: SharedString, from: f32) {
        self.distances.insert(id, on_its_way(from, 0., MOVE));
    }

    pub(crate) fn change_ids(&mut self, change: impl Fn(&SharedString) -> Option<SharedString>) {
        for springs in [&mut self.distances, &mut self.shares] {
            let moved = std::mem::take(springs).into_iter();
            *springs = moved
                .map(|(id, spring)| (change(&id).unwrap_or(id), spring))
                .collect();
        }
    }

    pub(crate) fn distance(&self, id: &SharedString) -> f32 {
        self.distances.get(id).map_or(0., Spring::value)
    }

    pub(crate) fn share(&self, id: &SharedString) -> f32 {
        let share = self.shares.get(id);
        share.map_or(1., |share| share.value().clamp(0., 1.))
    }

    pub(crate) fn leaving(&self) -> &[Leaving] {
        &self.leaving
    }

    /// Says whether something still moves.
    pub(crate) fn advance(&mut self, elapsed: Duration, cx: &App) -> bool {
        for springs in [&mut self.distances, &mut self.shares] {
            springs.retain(|_, spring| {
                spring.advance(elapsed, cx);
                !spring.is_still()
            });
        }
        self.leaving.retain_mut(|row| {
            row.share.advance(elapsed, cx);
            !row.share.is_still()
        });
        !(self.distances.is_empty() && self.shares.is_empty() && self.leaving.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    fn nodes(ids: &[&str]) -> Vec<TreeNode> {
        let node = |id: &&str| TreeNode {
            id: id.to_string().into(),
            label: id.to_string().into(),
            icon: None,
            depth: 0,
            is_expanded: None,
            is_page: false,
        };
        ids.iter().map(node).collect()
    }

    #[gpui::test]
    fn rows_go_from_where_they_were_and_end_in_their_places(cx: &mut TestAppContext) {
        let (old, new) = (nodes(&["a", "b", "c", "d"]), nodes(&["d", "a", "c", "e"]));
        let mut slides = Slides::default();
        slides.follow(&old, &new, &(0..10));
        let distances = ["d", "a", "c", "e"].map(|id| slides.distance(&id.into()));
        assert_eq!(distances, [3., -1., 0., 0.]);
        assert_eq!(slides.share(&"e".into()), 0.);
        let leaving: Vec<_> = slides
            .leaving()
            .iter()
            .map(|row| (&*row.node.id, row.top))
            .collect();
        assert_eq!(leaving, [("b", 1.)]);

        cx.update(|cx| {
            assert!(slides.advance(Duration::from_millis(50), cx));
            let share = slides.leaving()[0].share();
            slides.follow(&new, &old, &(0..10));
            assert_eq!(slides.share(&"b".into()), share);
            assert!(!slides.advance(Duration::from_secs(5), cx));
        });
        assert_eq!(
            (slides.distance(&"d".into()), slides.share(&"b".into())),
            (0., 1.)
        );
    }
}
