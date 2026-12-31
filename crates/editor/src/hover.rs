use crate::{view::Frame, viewport::VisibleLine};
use gpui::{Pixels, Point, point, px};
use std::ops::Range;

/// What the pointer is on, as far as it looks different there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Pointed {
    /// Where the line starts in the text.
    line: usize,
    /// The part of a mark on the line, relative to its start.
    mark: Option<Range<usize>>,
    is_row: bool,
}

impl Pointed {
    /// `origin` is the top left corner of the text column.
    pub fn at(
        position: Point<Pixels>,
        origin: Point<Pixels>,
        lines: &[VisibleLine],
    ) -> Option<Self> {
        let position = position - origin;
        let line = lines
            .iter()
            .find(|line| (line.y..line.y + line.layout.height).contains(&position.y))?;
        let position = position - point(px(0.), line.y);
        let mark = line.layout.pointed_mark(position);
        let row = line.layout.row_hover.as_ref();
        let is_row = row.is_some_and(|(area, _)| area.contains(&position));
        (mark.is_some() || is_row).then_some(Self {
            line: line.span.range.start,
            mark,
            is_row,
        })
    }

    pub fn in_frame(position: Point<Pixels>, frame: &Frame) -> Option<Self> {
        Self::at(position, frame.origin, &frame.lines)
    }

    pub fn mark_on(&self, line: &VisibleLine) -> Option<&Range<usize>> {
        let mark = self.mark.as_ref();
        mark.filter(|_| self.line == line.span.range.start)
    }

    pub fn is_on_row(&self, line: &VisibleLine) -> bool {
        self.is_row && self.line == line.span.range.start
    }
}
