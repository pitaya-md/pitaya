use crate::{
    line_layout::{HorizontalDirection, WidgetSlot},
    view::Editor,
    viewport::{VisibleLine, layout_line_with_known_sizes},
};
use gpui::{Context, Pixels, Window, px};
use std::ops::Range;
use text::{Bias, Selection};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Motion {
    Left,
    Right,
    Up,
    Down,
    /// Towards the left on the screen: backward, or forward in a right-to-left paragraph.
    WordLeft,
    WordRight,
    RowLeft,
    RowRight,
    PreviousWordStart,
    NextWordEnd,
    RowStart,
    RowEnd,
    DocumentStart,
    DocumentEnd,
    PageUp,
    PageDown,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VerticalDirection {
    Up,
    Down,
}

impl Editor {
    /// Moves every caret. With `extend`, the other end of each selection stays.
    pub(crate) fn move_selections(
        &mut self,
        motion: Motion,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        if self.is_reading && !extend {
            self.scroll_with(motion, window, cx);
            return;
        }
        let selections = self.selections.transform(|selection| {
            let collapses_to = match motion {
                Motion::Left if !extend => Some(selection.range().start),
                Motion::Right if !extend => Some(selection.range().end),
                _ => None,
            };
            if let Some(offset) = collapses_to
                && !selection.is_caret()
            {
                return Selection::caret(offset);
            }
            let moved = self.moved(selection, motion, window);
            Selection {
                anchor: if extend { selection.anchor } else { moved.head },
                ..moved
            }
        });
        let is_out = matches!(motion, Motion::Down | Motion::Right) && !extend;
        let stays = || {
            let moved = self.seated(selections.clone());
            moved.primary().head == self.selections.primary().head
        };
        if is_out && stays() && self.leave_last_table(cx) {
            return;
        }
        self.set_selections(selections, cx);
        window.notify_text_selection_changed(&self.focus_handle);
    }

    pub(crate) fn moved(&self, selection: Selection, motion: Motion, window: &Window) -> Selection {
        let offset = selection.head;
        let to = |head: usize, affinity: Bias| Selection {
            anchor: selection.anchor,
            head,
            affinity,
            goal_x: None,
        };
        match self.logical(motion, offset, window) {
            Motion::Left => self.step(selection, HorizontalDirection::Left, window),
            Motion::Right => self.step(selection, HorizontalDirection::Right, window),
            Motion::Up => self.move_vertically(selection, VerticalDirection::Up, window),
            Motion::Down => self.move_vertically(selection, VerticalDirection::Down, window),
            Motion::PageUp => self.move_by_page(selection, VerticalDirection::Up, window),
            Motion::PageDown => self.move_by_page(selection, VerticalDirection::Down, window),
            Motion::PreviousWordStart | Motion::WordLeft => {
                to(self.previous_word_start(offset), Bias::Right)
            }
            Motion::NextWordEnd | Motion::WordRight => to(self.next_word_end(offset), Bias::Left),
            Motion::DocumentStart => to(self.display.start, Bias::Right),
            Motion::DocumentEnd => to(self.display.text.len(), Bias::Left),
            motion @ (Motion::RowStart | Motion::RowEnd | Motion::RowLeft | Motion::RowRight) => {
                let line = self.line_around(offset, window);
                let start = line.span.range.start;
                let row = line.layout.caret(offset - start, selection.affinity).row;
                let (offset, affinity) = if matches!(motion, Motion::RowStart | Motion::RowLeft) {
                    line.layout.row_start(row)
                } else {
                    line.layout.row_end(row)
                };
                to(start + offset, affinity)
            }
        }
    }

    /// Swaps left and right for motions that depend on the direction of the paragraph.
    fn logical(&self, motion: Motion, offset: usize, window: &Window) -> Motion {
        let opposite = match motion {
            Motion::WordLeft => Motion::WordRight,
            Motion::WordRight => Motion::WordLeft,
            Motion::RowLeft => Motion::RowRight,
            Motion::RowRight => Motion::RowLeft,
            _ => return motion,
        };
        let line = self.display.line_at(self.display.text.row_at(offset));
        let is_rtl = self.display.has_rtl(&line) && {
            let line = self.line_around(offset, window);
            line.layout.is_rtl_at(offset - line.span.range.start)
        };
        if is_rtl { opposite } else { motion }
    }

    pub(crate) fn previous_word_start(&self, offset: usize) -> usize {
        let start = self.display.text.previous_word_start(offset);
        self.display.clip(start, Bias::Left).max(self.display.start)
    }

    pub(crate) fn next_word_end(&self, offset: usize) -> usize {
        let end = self.display.text.next_word_end(offset);
        self.display.clip(end, Bias::Right)
    }

    fn line_around(&self, offset: usize, window: &Window) -> VisibleLine {
        self.line_layout(self.display.text.row_at(offset), window)
    }

    fn line_layout(&self, row: usize, window: &Window) -> VisibleLine {
        layout_line_with_known_sizes(
            &self.display,
            row,
            self.heights(),
            self.widget_sizes(),
            window.text_system(),
        )
    }

    /// Moves by one character on the screen. In left-to-right text that is one character of the
    /// text, so only lines with right-to-left text need a layout.
    fn step(
        &self,
        selection: Selection,
        direction: HorizontalDirection,
        window: &Window,
    ) -> Selection {
        let offset = selection.head;
        let to = |head: usize, affinity: Bias| Selection {
            anchor: selection.anchor,
            head,
            affinity,
            goal_x: None,
        };
        let span = self.display.line_at(self.display.text.row_at(offset));
        let mut moves_forward = direction == HorizontalDirection::Right;
        if self.display.has_rtl(&span) {
            let line = self.line_around(offset, window);
            let start = line.span.range.start;
            let step = line
                .layout
                .step(offset - start, selection.affinity, direction);
            if let Some((offset, affinity)) = step {
                return to(start + offset, affinity);
            }
            let row = line.layout.caret(offset - start, selection.affinity).row;
            moves_forward ^= line.layout.is_rtl_at(offset - start);
            let rows = line.layout.rows_around(row);
            let (edge, affinity) = if moves_forward && row + 1 < rows.end {
                line.layout.row_start(row + 1)
            } else if !moves_forward && row > rows.start {
                line.layout.row_end(row - 1)
            } else if let Some(offset) = self.display.leave_cell(offset, moves_forward) {
                return to(offset, Bias::Right);
            } else if moves_forward {
                return to(self.next_line_start(&span.range), Bias::Right);
            } else {
                return to(self.previous_line_end(&span.rows), Bias::Left);
            };
            return to(start + edge, affinity);
        }
        let is_leaving = self.display.is_at_cell_edge(offset, moves_forward);
        if let Some(offset) = is_leaving
            .then(|| self.display.leave_cell(offset, moves_forward))
            .flatten()
        {
            return to(offset, Bias::Right);
        }
        if moves_forward {
            let unit = self.display.unit_after(offset);
            to(
                unit.map_or(self.display.text.len(), |unit| unit.end),
                Bias::Right,
            )
        } else {
            let unit = self.display.unit_before(offset);
            to(
                unit.map_or(self.display.start, |unit| unit.start),
                Bias::Right,
            )
        }
    }

    fn next_line_start(&self, line: &Range<usize>) -> usize {
        self.display.text.next_grapheme(line.end)
    }

    fn previous_line_end(&self, rows: &Range<usize>) -> usize {
        self.row_before(rows).map_or(self.display.start, |row| {
            self.display.text.line_range(row).end
        })
    }

    fn row_before(&self, rows: &Range<usize>) -> Option<usize> {
        (rows.start > self.display.first_row()).then(|| rows.start - 1)
    }

    fn move_vertically(
        &self,
        selection: Selection,
        direction: VerticalDirection,
        window: &Window,
    ) -> Selection {
        let line = self.line_around(selection.head, window);
        let caret = line
            .layout
            .caret(selection.head - line.span.range.start, selection.affinity);
        let goal_x = selection.goal_x.map_or(caret.x, px);
        let rows = line.layout.rows_around(caret.row);
        let target = match direction {
            VerticalDirection::Up if caret.row > rows.start => Some((line, caret.row - 1)),
            VerticalDirection::Down if caret.row + 1 < rows.end => Some((line, caret.row + 1)),
            VerticalDirection::Up => self.row_before(&line.span.rows).map(|row| {
                let line = self.line_layout(row, window);
                let last_row = line.layout.rows_at(goal_x).end - 1;
                (line, last_row)
            }),
            VerticalDirection::Down => {
                (line.span.rows.end < self.display.text.line_count()).then(|| {
                    let line = self.line_layout(line.span.rows.end, window);
                    let first_row = line.layout.rows_at(goal_x).start;
                    (line, first_row)
                })
            }
        };
        let (head, affinity) = match target {
            Some((line, row)) => enter_row(&line, row, goal_x, direction),
            None if direction == VerticalDirection::Up => (self.display.start, Bias::Right),
            None => (self.display.text.len(), Bias::Left),
        };
        Selection {
            anchor: selection.anchor,
            head,
            affinity,
            goal_x: Some(goal_x.as_f32()),
        }
    }

    fn move_by_page(
        &self,
        selection: Selection,
        direction: VerticalDirection,
        window: &Window,
    ) -> Selection {
        let Some(frame) = &self.frame else {
            return selection;
        };
        let line = self.line_around(selection.head, window);
        let caret = line
            .layout
            .caret(selection.head - line.span.range.start, selection.affinity);
        let goal_x = selection.goal_x.map_or(caret.x, px);
        let page = (frame.bounds.size.height - caret.height * 2.).max(caret.height);
        let y = self.heights().top(line.span.rows.start) + caret.top;
        let target = match direction {
            VerticalDirection::Up => y - page,
            VerticalDirection::Down => y + page,
        };
        let (head, affinity) = if target < Pixels::ZERO {
            (self.display.start, Bias::Right)
        } else if target > self.heights().total() {
            (self.display.text.len(), Bias::Left)
        } else {
            let (row, _) = self.heights().row_at(target);
            let line = self.line_layout(row, window);
            let top = self.heights().top(line.span.rows.start);
            line.offset_at(goal_x, target - top)
        };
        Selection {
            anchor: selection.anchor,
            head,
            affinity,
            goal_x: Some(goal_x.as_f32()),
        }
    }

    /// Adds a caret on the row above the first selection or below the last one.
    pub(crate) fn add_caret(&mut self, motion: Motion, window: &Window, cx: &mut Context<Self>) {
        let outermost = match motion {
            Motion::Up => self.selections.iter().next(),
            _ => self.selections.iter().last(),
        };
        let Some(outermost) = outermost else {
            return;
        };
        let moved = self.moved(outermost, motion, window);
        let caret = Selection {
            anchor: moved.head,
            ..moved
        };
        let others = self.selections.iter().collect::<Vec<_>>();
        self.set_selections(crate::Selections::new(caret, others), cx);
    }
}

/// Where the caret lands on a row it moves to vertically. A block widget is entered at the edge it
/// is reached from.
fn enter_row(
    line: &VisibleLine,
    row: usize,
    x: Pixels,
    direction: VerticalDirection,
) -> (usize, Bias) {
    let start = line.span.range.start;
    let (offset, affinity) = match line.layout.row_widget_slot(row) {
        Some(WidgetSlot::Block) if direction == VerticalDirection::Down => {
            line.layout.row_start(row)
        }
        Some(WidgetSlot::Block) => line.layout.row_end(row),
        _ => line.layout.offset_in_row(row, x),
    };
    (start + offset, affinity)
}
