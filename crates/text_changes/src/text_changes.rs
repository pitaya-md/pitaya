//! What changed from one text to the next: the lines around each change, with the words that differ.

use std::{borrow::Cow, ops::Range, sync::Arc, time::Duration};

use similar::{ChangeTag, TextDiff, TextDiffConfig};

/// Unchanged lines that stay around a change.
const CONTEXT: usize = 3;
const LONGEST_DIFF: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangeRow {
    /// So many lines without a change.
    Hidden(usize),
    Line {
        kind: LineKind,
        text: Arc<str>,
        /// The words that differ from the line that this one replaces.
        changed: Vec<Range<usize>>,
    },
}

/// Every line of both texts in order. After `patience` a difference can be longer than needed, but it
/// is still correct. Use this and [`words`] instead of `similar`, because each crate that calls that
/// library adds its own copy of all its algorithms to the app.
pub fn lines(before: &str, after: &str, patience: Duration) -> Vec<(LineKind, String)> {
    pieces(&configured(patience).diff_lines(before, after))
}

/// Every word of both texts, and the space between them, as [`lines`] gives the lines.
pub fn words(before: &str, after: &str, patience: Duration) -> Vec<(LineKind, String)> {
    pieces(&configured(patience).diff_words(before, after))
}

fn configured(patience: Duration) -> TextDiffConfig {
    let mut config = TextDiff::configure();
    config.timeout(patience);
    config
}

fn pieces(diff: &TextDiff<'_, '_, str>) -> Vec<(LineKind, String)> {
    let changes = diff.iter_all_changes();
    changes
        .map(|change| (change.tag().into(), change.value().to_owned()))
        .collect()
}

impl From<ChangeTag> for LineKind {
    fn from(tag: ChangeTag) -> Self {
        match tag {
            ChangeTag::Equal => Self::Same,
            ChangeTag::Insert => Self::Added,
            ChangeTag::Delete => Self::Removed,
        }
    }
}

/// What changed from one text to the next.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub rows: Vec<ChangeRow>,
}

impl Changes {
    pub fn between(before: &str, after: &str) -> Self {
        let diff = TextDiff::configure()
            .timeout(LONGEST_DIFF)
            .diff_lines(before, after);
        let mut changes = Self::default();
        let mut shown = 0;
        for group in diff.grouped_ops(CONTEXT) {
            let start = group.first().map_or(shown, |op| op.old_range().start);
            changes.hide(start - shown);
            shown = group.last().map_or(shown, |op| op.old_range().end);
            for op in &group {
                for change in diff.iter_inline_changes(op) {
                    changes.push(change.tag(), change.iter_strings_lossy());
                }
            }
        }
        if !changes.rows.is_empty() {
            changes.hide(before.lines().count().saturating_sub(shown));
        }
        changes
    }

    fn hide(&mut self, lines: usize) {
        if lines > 0 {
            self.rows.push(ChangeRow::Hidden(lines));
        }
    }

    fn push<'a>(&mut self, tag: ChangeTag, parts: impl Iterator<Item = (bool, Cow<'a, str>)>) {
        let mut text = String::new();
        let mut changed = Vec::new();
        for (is_changed, part) in parts {
            let part = part.trim_end_matches(['\r', '\n']);
            if is_changed && !part.is_empty() {
                changed.push(text.len()..text.len() + part.len());
            }
            text.push_str(part);
        }
        self.rows.push(ChangeRow::Line {
            kind: tag.into(),
            text: text.into(),
            changed,
        });
    }
}

/// How many words came and went from one text to the next.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WordCount {
    pub added: usize,
    pub removed: usize,
}

impl WordCount {
    pub fn between(before: &str, after: &str) -> Self {
        let lines = TextDiff::configure()
            .timeout(LONGEST_DIFF)
            .diff_lines(before, after);
        let mut count = Self::default();
        for op in lines.ops() {
            let side = |tag| {
                let changes = lines.iter_changes(op);
                let changes = changes.filter(move |change| change.tag() == tag);
                changes.map(|change| change.value()).collect::<String>()
            };
            let (removed, added) = (side(ChangeTag::Delete), side(ChangeTag::Insert));
            let words = TextDiff::configure()
                .timeout(LONGEST_DIFF)
                .diff_words(&removed, &added);
            for change in words.iter_all_changes() {
                if change.value().trim().is_empty() {
                    continue;
                }
                match change.tag() {
                    ChangeTag::Equal => {}
                    ChangeTag::Insert => count.added += 1,
                    ChangeTag::Delete => count.removed += 1,
                }
            }
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_words_that_changed_are_counted() {
        let count = WordCount::between(
            "one two three\nsame\n",
            "one 2 three four\nsame\nnew line\n",
        );
        let expected = WordCount {
            added: 4,
            removed: 1,
        };
        assert_eq!(count, expected);
    }
}
