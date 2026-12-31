//! Text that the user selected in a view.

use std::ops::Range;

use rustc_hash::FxHashMap;

use crate::boxes::{BoxId, BoxTree};

/// What is selected of the text of each box.
pub(crate) type SelectedRanges = FxHashMap<BoxId, Range<usize>>;

/// A place in the text of a box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TextPlace {
    pub(crate) id: BoxId,
    pub(crate) offset: usize,
}

#[derive(Debug, Default)]
pub(crate) struct Selection {
    anchor: Option<TextPlace>,
    pub(crate) ranges: SelectedRanges,
    /// The boxes with text, in the order of the document, while the user selects.
    order: Vec<BoxId>,
    pub(crate) is_dragging: bool,
}

impl Selection {
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    pub(crate) fn start(&mut self, tree: &BoxTree, place: TextPlace) {
        self.order = text_boxes(tree);
        self.anchor = Some(place);
        self.ranges.clear();
        self.is_dragging = true;
    }

    /// Selects one stretch of the text of a box, such as a word.
    pub(crate) fn select(&mut self, tree: &BoxTree, id: BoxId, range: Range<usize>) {
        self.start(
            tree,
            TextPlace {
                id,
                offset: range.start,
            },
        );
        self.extend(
            tree,
            TextPlace {
                id,
                offset: range.end,
            },
        );
    }

    pub(crate) fn select_all(&mut self, tree: &BoxTree) {
        self.order = text_boxes(tree);
        let ranges = self.order.iter().filter_map(|id| {
            let length = tree[*id].inline()?.text.len();
            (length > 0).then_some((*id, 0..length))
        });
        self.ranges = ranges.collect();
        self.is_dragging = false;
    }

    /// Selects from where the user began to a place.
    pub(crate) fn extend(&mut self, tree: &BoxTree, head: TextPlace) {
        let Some(anchor) = self.anchor else {
            return;
        };
        let position = |place: &TextPlace| self.order.iter().position(|id| *id == place.id);
        let (Some(from), Some(to)) = (position(&anchor), position(&head)) else {
            return;
        };
        let ((first, start), (last, end)) = if (from, anchor.offset) <= (to, head.offset) {
            ((from, anchor.offset), (to, head.offset))
        } else {
            ((to, head.offset), (from, anchor.offset))
        };
        self.ranges.clear();
        for (index, id) in self.order.iter().enumerate().take(last + 1).skip(first) {
            let Some(content) = tree.get(*id).and_then(|layout_box| layout_box.inline()) else {
                continue;
            };
            let from = if index == first { start } else { 0 };
            let to = if index == last {
                end
            } else {
                content.text.len()
            };
            if from < to {
                self.ranges.insert(*id, from..to);
            }
        }
    }

    pub(crate) fn text(&self, tree: &BoxTree) -> String {
        let mut text = String::new();
        let mut last_parent = None;
        for id in text_boxes(tree) {
            let Some(range) = self.ranges.get(&id) else {
                continue;
            };
            let layout_box = &tree[id];
            let Some(part) = layout_box
                .inline()
                .and_then(|content| content.text.get(range.clone()))
            else {
                continue;
            };
            if !text.is_empty() {
                // Cells of one row are separated as spreadsheets expect it.
                let is_cell = layout_box.display == crate::style::Display::Cell;
                let is_same_row = is_cell && layout_box.parent == last_parent;
                text.push(if is_same_row { '\t' } else { '\n' });
            }
            last_parent = layout_box.parent;
            text.extend(part.chars().filter(|character| *character != '\u{fffc}'));
        }
        text
    }
}

fn text_boxes(tree: &BoxTree) -> Vec<BoxId> {
    tree.inline_boxes()
        .filter(|id| tree[*id].style.selects_text)
        .collect()
}
