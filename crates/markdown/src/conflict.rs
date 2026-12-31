use std::ops::Range;

use crate::{Block, Span, cursor::LineBounds};

/// What `merge` writes around the two versions of a conflict.
pub(crate) const OPENING: &str = "<<<<<<< LOCAL";
pub(crate) const SEPARATOR: &str = "=======";
pub(crate) const CLOSING: &str = ">>>>>>> REMOTE";

/// Two versions of the same lines, as sync leaves them for a person to decide.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    /// The line `<<<<<<< LOCAL`.
    pub opening: Span,
    /// The line `=======`, unless a person took it away.
    pub separator: Option<Span>,
    /// The line `>>>>>>> REMOTE`.
    pub closing: Span,
    pub children: Vec<Block>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConflictSide {
    /// What this computer had.
    Local,
    /// What another device sent.
    Remote,
}

impl Conflict {
    /// The version of this computer and the one of another device.
    pub fn sides(&self) -> (&[Block], &[Block]) {
        let end = self.separator.unwrap_or(self.closing).start();
        let local = |block: &Block| block.span.start() < end;
        self.children.split_at(self.children.partition_point(local))
    }
}

/// The conflicts among the lines of `range`, without blocks. Their spans are relative to the
/// source.
pub(crate) fn find_conflicts(source: &str, range: Range<usize>) -> Vec<Conflict> {
    let mut conflicts = Vec::new();
    let mut open: Option<(Span, Option<Span>)> = None;
    let mut next = range.start;
    while next < range.end {
        let line = LineBounds::at(source, next);
        next = line.next;
        let span = Span::new(line.start, line.end);
        match (line.text(source), open) {
            (OPENING, None) => open = Some((span, None)),
            (SEPARATOR, Some((opening, None))) => open = Some((opening, Some(span))),
            (CLOSING, Some((opening, separator))) => {
                open = None;
                conflicts.push(Conflict {
                    opening,
                    separator,
                    closing: span,
                    children: Vec::new(),
                });
            }
            _ => {}
        }
    }
    conflicts
}
