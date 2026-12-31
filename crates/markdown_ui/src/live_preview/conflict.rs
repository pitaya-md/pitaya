//! The two versions of the same lines that sync leaves for a person to decide.

use super::{
    decorate::{Line, row_at},
    widgets::{KeptSides, Widgets},
};
use crate::{
    callout::CalloutKind,
    style::{Mark, MarkdownStyle},
};
use editor::Decoration;
use markdown::{Conflict, ConflictSide, Span};
use std::ops::Range;

/// Where the lines are that start, divide and end a conflict.
pub(super) struct Versions {
    opening: Range<usize>,
    separator: Option<Range<usize>>,
    closing: Range<usize>,
}

impl Versions {
    pub fn new(conflict: &Conflict, resolve: impl Fn(Span) -> Range<usize>) -> Self {
        Self {
            opening: resolve(conflict.opening),
            separator: conflict.separator.map(&resolve),
            closing: resolve(conflict.closing),
        }
    }

    pub fn start(&self) -> usize {
        self.opening.start
    }

    /// Shows each version in a box with a title in the place of the line that starts it.
    pub fn decorate(
        &self,
        lines: &[Line],
        style: &MarkdownStyle,
        widgets: &mut Widgets,
        decorations: &mut Vec<Decoration>,
    ) {
        let closing = &self.closing;
        let middle = self.separator.as_ref().unwrap_or(closing);
        let local = (ConflictSide::Local, "note", &self.opening, middle.start);
        let remote = self.separator.as_ref();
        let remote = remote.map(|line| (ConflictSide::Remote, "warning", line, closing.start));
        let syntax = style.mark(Mark::Syntax, 0);
        for (side, look, marker, end) in std::iter::once(local).chain(remote) {
            let kind = CalloutKind::new(look, style.callout_types());
            let boxes = &style.callout(&kind).lines;
            let rows = &lines[row_at(lines, marker.start)..=row_at(lines, end - 1)];
            for (index, row) in rows.iter().enumerate() {
                let line = boxes.line(index == 0, index + 1 == rows.len());
                decorations.push(Decoration::line(row.range.start, line.clone()));
            }
            decorations.push(Decoration::mark(marker.clone(), syntax.clone()));
            let title = widgets.conflict_title(&kind, side);
            decorations
                .push(Decoration::replace(marker.clone(), title).revealed_by(marker.clone()));
            let buttons = widgets.conflict_buttons(side, marker.start - self.opening.start);
            decorations.push(Decoration::inline(marker.start, -1, buttons));
        }
        decorations.push(Decoration::mark(closing.clone(), syntax.clone()));
        let gap = Decoration::gap(closing.start - 1..closing.end);
        decorations.push(gap.revealed_inside(closing.clone()));
    }

    /// The lines of the conflict, and what stays of them.
    pub fn keep(&self, source: &str, kept: KeptSides) -> (Range<usize>, String) {
        let next_line = |line: &Range<usize>| {
            let next = source[line.end..].find('\n');
            next.map_or(source.len(), |len| line.end + len + 1)
        };
        let closing = &self.closing;
        let separator = self.separator.as_ref();
        let middle = separator.map_or(closing.start, |separator| separator.start);
        let local = &source[next_line(&self.opening)..middle];
        let remote = &source[separator.map_or(closing.start, next_line)..closing.start];
        let text = match kept {
            KeptSides::One(ConflictSide::Local) => local.to_owned(),
            KeptSides::One(ConflictSide::Remote) => remote.to_owned(),
            KeptSides::Both => [local, remote].concat(),
        };
        (self.opening.start..next_line(closing), text)
    }
}
