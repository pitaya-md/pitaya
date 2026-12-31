use std::{borrow::Cow, ops::Range, time::Duration};

use gpui::SharedString;
use similar::{ChangeTag, TextDiff};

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
        text: SharedString,
        /// The words that differ from the line that this one replaces.
        changed: Vec<Range<usize>>,
    },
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
        let kind = match tag {
            ChangeTag::Equal => LineKind::Same,
            ChangeTag::Insert => LineKind::Added,
            ChangeTag::Delete => LineKind::Removed,
        };
        self.rows.push(ChangeRow::Line {
            kind,
            text: text.into(),
            changed,
        });
    }
}
