//! The two versions of the same lines that sync leaves for a person to decide.

use crate::{
    callout::CalloutKind,
    parts::{Element, Line, LineLook, Part, Place, row_at},
};
use markdown::{BlockKind, Conflict, ConflictSide, Document, Span};
use note_style::Mark;
use std::ops::Range;
use theme::CalloutTypes;

/// What stays of a conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptSides {
    One(ConflictSide),
    Both,
}

/// The lines of the conflict that starts at `offset`, and what stays of them.
pub fn decide(
    source: &str,
    document: &Document,
    offset: usize,
    kept: KeptSides,
) -> Option<(Range<usize>, String)> {
    let frontmatter = document.frontmatter().into_iter();
    let in_properties = frontmatter.flat_map(|frontmatter| {
        let conflicts = frontmatter.conflicts(source).into_iter();
        conflicts.map(|conflict| Versions::new(&conflict, |span| frontmatter.resolve(span)))
    });
    let pieces = document.pieces_in(offset..offset);
    let in_text = pieces.flat_map(|piece| {
        piece
            .blocks()
            .iter()
            .filter_map(move |block| match &block.kind {
                BlockKind::Conflict(conflict) => {
                    Some(Versions::new(conflict, |span| piece.resolve(span)))
                }
                _ => None,
            })
    });
    let mut found = in_properties.chain(in_text);
    let versions = found.find(|versions| versions.opening.start == offset)?;
    Some(versions.keep(source, kept))
}

/// Where the lines are that start, divide and end a conflict.
pub(crate) struct Versions {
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

    /// Shows each version in a box with a title in the place of the line that starts it.
    pub fn visit_parts(
        &self,
        lines: &[Line],
        callout_types: &CalloutTypes,
        visit: &mut impl FnMut(Part),
    ) {
        let syntax = |range: &Range<usize>| Part::Mark {
            range: range.clone(),
            mark: Mark::Syntax,
            heading_level: 0,
        };
        let closing = &self.closing;
        let middle = self.separator.as_ref().unwrap_or(closing);
        let local = (ConflictSide::Local, "note", &self.opening, middle.start);
        let remote = self.separator.as_ref();
        let remote = remote.map(|line| (ConflictSide::Remote, "warning", line, closing.start));
        for (side, look, marker, end) in std::iter::once(local).chain(remote) {
            let kind = CalloutKind::new(look, callout_types);
            let rows = &lines[row_at(lines, marker.start)..=row_at(lines, end - 1)];
            for (index, row) in rows.iter().enumerate() {
                let look = LineLook::Callout {
                    kind: &kind,
                    is_first: index == 0,
                    is_last: index + 1 == rows.len(),
                };
                visit(Part::Line {
                    start: row.range.start,
                    look,
                });
            }
            visit(syntax(marker));
            visit(Part::Replaced {
                range: marker.clone(),
                element: Element::ConflictTitle { kind: &kind, side },
                revealed_by: marker.clone(),
            });
            visit(Part::Inserted {
                offset: marker.start,
                place: Place::Before,
                element: Element::ConflictButtons {
                    side,
                    distance: marker.start - self.opening.start,
                },
            });
        }
        visit(syntax(closing));
        visit(Part::Gap {
            range: closing.start - 1..closing.end,
            revealed_inside: closing.clone(),
        });
    }

    /// The lines of the conflict, and what stays of them.
    fn keep(&self, source: &str, kept: KeptSides) -> (Range<usize>, String) {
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
