use std::time::{Duration, Instant};

use gpui::SharedString;
use rustc_hash::FxHashSet;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::TreeNode;

/// How long the user can wait between two letters of one name.
const TYPING_PAUSE: Duration = Duration::from_secs(1);

/// The nodes that the user selected together.
#[derive(Default)]
pub(crate) struct Marks {
    ids: FxHashSet<SharedString>,
    /// Where a range starts. Without one it starts at the cursor.
    anchor: Option<SharedString>,
}

impl Marks {
    pub(crate) fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub(crate) fn has(&self, id: &SharedString) -> bool {
        self.ids.contains(id)
    }

    pub(crate) fn clear(&mut self) {
        self.ids.clear();
        self.anchor = None;
    }

    /// Adds a node, or takes it out. The first one takes `cursor` along.
    pub(crate) fn toggle(&mut self, node: &TreeNode, cursor: Option<&TreeNode>) {
        if self.ids.is_empty()
            && let Some(cursor) = cursor.filter(|cursor| cursor.id != node.id)
        {
            self.ids.insert(cursor.id.clone());
        }
        if !self.ids.remove(&node.id) {
            self.ids.insert(node.id.clone());
        }
        self.anchor = Some(node.id.clone());
    }

    /// Marks only the rows from where the range starts to `to`.
    pub(crate) fn extend(&mut self, nodes: &[TreeNode], cursor: Option<usize>, to: usize) {
        let anchor = self.anchor.as_ref();
        let anchor = anchor.and_then(|id| nodes.iter().position(|node| node.id == *id));
        let anchor = anchor.or(cursor).unwrap_or(to);
        self.anchor = nodes.get(anchor).map(|node| node.id.clone());
        let range = nodes.get(anchor.min(to)..=anchor.max(to));
        self.ids = range
            .into_iter()
            .flatten()
            .map(|node| node.id.clone())
            .collect();
    }

    pub(crate) fn mark_all(&mut self, nodes: &[TreeNode]) {
        self.ids = nodes.iter().map(|node| node.id.clone()).collect();
    }

    /// Forgets the nodes that are not in the tree any more.
    pub(crate) fn keep_within(&mut self, nodes: &[TreeNode]) {
        if !self.ids.is_empty() {
            let rows: FxHashSet<_> = nodes.iter().map(|node| &node.id).collect();
            self.ids.retain(|id| rows.contains(id));
        }
    }

    pub(crate) fn change_ids(&mut self, change: impl Fn(&SharedString) -> Option<SharedString>) {
        let ids = std::mem::take(&mut self.ids).into_iter();
        self.ids = ids.map(|id| change(&id).unwrap_or(id)).collect();
        if let Some(anchor) = &mut self.anchor
            && let Some(id) = change(anchor)
        {
            *anchor = id;
        }
    }

    /// The marked nodes in the order of the rows, without those that another one holds.
    pub(crate) fn outermost<'a>(&self, nodes: &'a [TreeNode]) -> Vec<&'a TreeNode> {
        let mut holder: Option<usize> = None;
        let mut found = Vec::new();
        for node in nodes {
            if holder.is_some_and(|depth| node.depth > depth) {
                continue;
            }
            holder = self.has(&node.id).then_some(node.depth);
            if holder.is_some() {
                found.push(node);
            }
        }
        found
    }
}

/// The start of a name that the user types to get to it.
#[derive(Default)]
pub(crate) struct TypedName {
    text: String,
    last: Option<Instant>,
}

impl TypedName {
    pub(crate) fn is_under_way(&self, now: Instant) -> bool {
        self.last
            .is_some_and(|last| now.duration_since(last) < TYPING_PAUSE)
    }

    /// Adds what the user typed, and finds the next row with such a name. The same letter again goes
    /// to the row after that.
    pub(crate) fn find(
        &mut self,
        typed: &str,
        nodes: &[TreeNode],
        cursor: Option<usize>,
        now: Instant,
    ) -> Option<usize> {
        if !self.is_under_way(now) {
            self.text.clear();
        }
        self.last = Some(now);
        self.text.push_str(&folded(typed));
        let next = cursor.map_or(0, |cursor| cursor + 1);
        let is_first = self.text == folded(typed);
        let start = if is_first { next } else { cursor.unwrap_or(0) };
        find_name(nodes, &self.text, start).or_else(|| {
            let mut letters = self.text.chars();
            let first = letters.next()?;
            let repeats = letters.all(|letter| letter == first);
            repeats.then(|| find_name(nodes, first.encode_utf8(&mut [0; 4]), next))?
        })
    }
}

fn find_name(nodes: &[TreeNode], start_of_name: &str, from: usize) -> Option<usize> {
    let rows = (from..nodes.len()).chain(0..from.min(nodes.len()));
    rows.into_iter()
        .find(|row| folded(&nodes[*row].label).starts_with(start_of_name))
}

/// Without case and accents.
fn folded(text: &str) -> String {
    let letters = text.nfkd().filter(|letter| !is_combining_mark(*letter));
    letters.flat_map(char::to_lowercase).collect()
}
