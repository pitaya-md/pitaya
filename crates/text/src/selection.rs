use crate::change::{Bias, ChangeSet};
use smallvec::{SmallVec, smallvec};
use std::{ops::Range, sync::Arc};

/// One selected range. `head` is the end that moves; a caret is a selection whose ends are equal.
#[derive(Clone, Copy, Debug)]
pub struct Selection {
    pub anchor: usize,
    pub head: usize,
    /// Which character the caret is drawn next to when `head` has two visual positions.
    pub affinity: Bias,
    /// Where a caret that moves up and down wants to be, in pixels from the start of the row.
    pub goal_x: Option<f32>,
}

impl PartialEq for Selection {
    fn eq(&self, other: &Self) -> bool {
        self.anchor == other.anchor && self.head == other.head
    }
}

impl Eq for Selection {}

impl Selection {
    pub fn new(anchor: usize, head: usize) -> Self {
        Self {
            anchor,
            head,
            affinity: Bias::Right,
            goal_x: None,
        }
    }

    pub fn caret(offset: usize) -> Self {
        Self::new(offset, offset)
    }

    pub fn with_affinity(self, affinity: Bias) -> Self {
        Self { affinity, ..self }
    }

    #[inline]
    pub fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }

    #[inline]
    pub fn is_caret(&self) -> bool {
        self.anchor == self.head
    }

    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    pub fn with_range(self, range: Range<usize>) -> Self {
        let (anchor, head) = if self.is_reversed() {
            (range.end, range.start)
        } else {
            (range.start, range.end)
        };
        Self {
            anchor,
            head,
            ..self
        }
    }

    pub fn map(self, changes: &ChangeSet) -> Self {
        if self.is_caret() {
            let offset = changes.map_offset(self.head, Bias::Left);
            return Self {
                anchor: offset,
                head: offset,
                ..self
            };
        }
        let range = self.range();
        let start = changes.map_offset(range.start, Bias::Right);
        let end = changes.map_offset(range.end, Bias::Left).max(start);
        self.with_range(start..end)
    }
}

/// One or more selections, sorted and disjoint. One of them is primary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Selections {
    ranges: Arc<SmallVec<[Selection; 1]>>,
    primary: usize,
}

impl Default for Selections {
    fn default() -> Self {
        Self::single(Selection::caret(0))
    }
}

impl From<Selection> for Selections {
    fn from(selection: Selection) -> Self {
        Self::single(selection)
    }
}

impl Selections {
    pub fn single(selection: Selection) -> Self {
        Self {
            ranges: Arc::new(smallvec![selection]),
            primary: 0,
        }
    }

    /// Sorts the selections and merges those that overlap. `primary` is the first selection, and
    /// stays primary when others are merged into it.
    pub fn new(primary: Selection, others: impl IntoIterator<Item = Selection>) -> Self {
        let mut ranges: SmallVec<[(Selection, bool); 1]> = smallvec![(primary, true)];
        ranges.extend(others.into_iter().map(|selection| (selection, false)));
        ranges.sort_by_key(|(selection, _)| {
            let range = selection.range();
            (range.start, range.end)
        });
        let mut merged: SmallVec<[Selection; 1]> = SmallVec::with_capacity(ranges.len());
        let mut primary = 0;
        for (selection, is_primary) in ranges {
            let range = selection.range();
            match merged.last_mut() {
                Some(last) if touches(&last.range(), &range) => {
                    let union = last.range().start..last.range().end.max(range.end);
                    let template = if is_primary || last.is_caret() {
                        selection
                    } else {
                        *last
                    };
                    *last = template.with_range(union);
                }
                _ => merged.push(selection),
            }
            if is_primary {
                primary = merged.len() - 1;
            }
        }
        Self {
            ranges: Arc::new(merged),
            primary,
        }
    }

    #[inline]
    pub fn primary(&self) -> Selection {
        self.ranges[self.primary]
    }

    #[inline]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = Selection> + '_ {
        self.ranges.iter().copied()
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.ranges.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    /// Transforms every selection, then sorts and merges the results.
    pub fn transform(&self, mut transform: impl FnMut(Selection) -> Selection) -> Self {
        let primary = transform(self.primary());
        let others = self
            .ranges
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != self.primary)
            .map(|(_, selection)| transform(*selection))
            .collect::<SmallVec<[Selection; 1]>>();
        Self::new(primary, others)
    }

    pub fn map(&self, changes: &ChangeSet) -> Self {
        self.transform(|selection| selection.map(changes))
    }
}

fn touches(previous: &Range<usize>, next: &Range<usize>) -> bool {
    if previous.is_empty() || next.is_empty() {
        next.start <= previous.end
    } else {
        next.start < previous.end
    }
}
