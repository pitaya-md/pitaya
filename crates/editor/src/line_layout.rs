mod builder;

pub(crate) use builder::{TableLine, has_rtl, layout_line, measure_cells, table_space};

use crate::{decoration::LineStyle, display::LayerId, widget::Widget};
use gpui::{Bounds, Hsla, Pixels, Point, StrikethroughStyle, TextStyle, UnderlineStyle, point, px};
use smallvec::SmallVec;
use std::{ops::Range, sync::Arc};
use text::Bias;
use unicode_bidi::Level;

/// A line after decorations, shaping and wrapping. Offsets are relative to the start of the line
/// and positions to its top left corner, so a layout stays valid when the text before it changes.
#[derive(Debug)]
pub(crate) struct LineLayout {
    len: usize,
    pub styles: Vec<RunStyle>,
    pub pieces: Vec<Piece>,
    cells: Vec<Cell>,
    pub fragments: Vec<Fragment>,
    pub rows: Vec<Row>,
    pub widgets: Vec<PlacedWidget>,
    pub line_styles: SmallVec<[Arc<LineStyle>; 1]>,
    /// The part of the line between the blocks above and below it.
    pub text_box: Bounds<Pixels>,
    pub height: Pixels,
    base_level: Level,
    has_rtl: bool,
    /// The cells of a row of a table, from left to right. Other lines have none.
    columns: SmallVec<[Column; 0]>,
    /// The line below a row of a table.
    pub separator: Option<(Bounds<Pixels>, Hsla)>,
    /// Behind the cells of a row of a table.
    pub row_background: Option<(Bounds<Pixels>, Hsla)>,
    /// In the place of `row_background` while the pointer is on the row.
    pub row_hover: Option<(Bounds<Pixels>, Hsla)>,
}

/// The place of a cell, whose rows are next to those of the other cells.
#[derive(Clone, Debug)]
struct Column {
    range: Range<usize>,
    x: Range<Pixels>,
    rows: Range<usize>,
    /// The style of its text before marks apply.
    style: usize,
    is_rtl: bool,
}

/// What is behind a run of characters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextBox {
    pub color: Hsla,
    pub corner_radius: Pixels,
    pub outset: Pixels,
    pub border: Option<Hsla>,
}

/// The resolved look of a run of characters.
#[derive(Clone, Debug)]
pub(crate) struct RunStyle {
    pub text: TextStyle,
    pub font_size: Pixels,
    pub background: Option<TextBox>,
    pub rise: Pixels,
    pub underline: Option<UnderlineStyle>,
    pub strikethrough: Option<StrikethroughStyle>,
    pub ascent: Pixels,
    pub descent: Pixels,
    /// The distances from the baseline to the edges of the row this style asks for.
    above: Pixels,
    below: Pixels,
    pub hover: Option<Box<RunHover>>,
}

/// The look of a run while the pointer is on the mark it belongs to.
#[derive(Clone, Debug)]
pub(crate) struct RunHover {
    /// The part of the mark that is on the line.
    pub mark: Range<usize>,
    pub color: Hsla,
    pub background: Option<TextBox>,
    pub underline: Option<UnderlineStyle>,
}

impl RunStyle {
    /// The look under the pointer, when that is on the mark `pointed`.
    fn hovered(&self, pointed: Option<&Range<usize>>) -> Option<&RunHover> {
        let hover = self.hover.as_deref();
        hover.filter(|hover| Some(&hover.mark) == pointed)
    }

    pub fn color(&self, pointed: Option<&Range<usize>>) -> Hsla {
        let hover = self.hovered(pointed);
        hover.map_or(self.text.color, |hover| hover.color)
    }

    pub fn background(&self, pointed: Option<&Range<usize>>) -> Option<TextBox> {
        let hover = self.hovered(pointed);
        hover.map_or(self.background, |hover| hover.background)
    }

    pub fn underline(&self, pointed: Option<&Range<usize>>) -> Option<&UnderlineStyle> {
        match self.hovered(pointed) {
            Some(hover) => hover.underline.as_ref(),
            None => self.underline.as_ref(),
        }
    }
}

/// Text shaped in one go: one font size and one direction.
#[derive(Debug)]
pub(crate) struct Piece {
    pub layout: Arc<gpui::LineLayout>,
    shown_start: usize,
    /// The style of the text from each index on, sorted by index.
    pub styles: SmallVec<[(usize, usize); 2]>,
}

/// The part of a piece that is on one row.
#[derive(Debug)]
pub(crate) struct Fragment {
    pub piece: usize,
    pub text: Range<usize>,
    /// Added to the glyph positions of the piece.
    pub offset: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CellKind {
    Text,
    Space,
    Tab,
    Indent,
    Widget {
        index: usize,
        slot: WidgetSlot,
        after_caret: bool,
    },
}

/// One character or widget: the unit of hit testing and caret placement. Cells are in the order of
/// the text.
#[derive(Clone, Debug)]
pub(crate) struct Cell {
    pub range: Range<usize>,
    pub x: Range<Pixels>,
    pub style: usize,
    kind: CellKind,
    piece: Option<usize>,
    /// Where the cell is in the shown text of the line.
    shown: Range<usize>,
    level: Level,
}

impl Cell {
    pub fn is_widget(&self) -> bool {
        matches!(self.kind, CellKind::Widget { .. })
    }

    fn width(&self) -> Pixels {
        self.x.end - self.x.start
    }

    fn leading(&self) -> Pixels {
        if self.level.is_rtl() {
            self.x.end
        } else {
            self.x.start
        }
    }

    fn trailing(&self) -> Pixels {
        if self.level.is_rtl() {
            self.x.start
        } else {
            self.x.end
        }
    }

    fn is_blank(&self) -> bool {
        matches!(
            self.kind,
            CellKind::Space | CellKind::Tab | CellKind::Indent
        )
    }

    fn is_before(&self, offset: usize) -> bool {
        self.range.end < offset
            || self.range.end == offset
                && !matches!(
                    self.kind,
                    CellKind::Widget {
                        after_caret: true,
                        ..
                    }
                )
    }
}

/// One visual row of a wrapped line.
#[derive(Clone, Debug)]
pub(crate) struct Row {
    cells: Range<usize>,
    pub fragments: Range<usize>,
    pub top: Pixels,
    pub height: Pixels,
    pub baseline: Pixels,
    pub x: Range<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WidgetSlot {
    Inline,
    /// As wide as the text column.
    Block,
}

/// A widget to measure.
pub(crate) struct WidgetRequest<'a> {
    pub widget: &'a Widget,
    pub layer: LayerId,
    /// Relative to the text, not to the line.
    pub range: Range<usize>,
    pub slot: WidgetSlot,
    pub available_width: Pixels,
    pub text_style: &'a TextStyle,
}

#[derive(Clone, Debug)]
pub(crate) struct PlacedWidget {
    pub bounds: Bounds<Pixels>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Caret {
    pub row: usize,
    pub x: Pixels,
    pub top: Pixels,
    pub height: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HorizontalDirection {
    Left,
    Right,
}

#[derive(Clone, Copy)]
enum Edge {
    Leading,
    Trailing,
}

impl LineLayout {
    fn offset_vertically(&mut self, by: Pixels) {
        for row in &mut self.rows {
            row.top += by;
        }
        for widget in &mut self.widgets {
            widget.bounds.origin.y += by;
        }
        self.text_box.origin.y += by;
        self.height += by;
    }

    /// Whether the paragraph around `offset` runs from right to left.
    pub fn is_rtl_at(&self, offset: usize) -> bool {
        self.column_at(offset)
            .map_or(self.is_rtl(), |column| column.is_rtl)
    }

    fn is_rtl(&self) -> bool {
        self.base_level.is_rtl()
    }

    /// Puts the layout of a cell to the right of the others. Its offsets are relative to `start`.
    fn push_column(&mut self, cell: Self, start: usize, x: Range<Pixels>) {
        let (styles, pieces, cells) = (self.styles.len(), self.pieces.len(), self.cells.len());
        let (fragments, rows) = (self.fragments.len(), self.rows.len());
        let widgets = self.widgets.len();
        self.columns.push(Column {
            range: start..start + cell.len,
            x,
            rows: rows..rows + cell.rows.len(),
            style: styles,
            is_rtl: cell.is_rtl(),
        });
        self.styles.extend(cell.styles.into_iter().map(|mut style| {
            if let Some(hover) = &mut style.hover {
                hover.mark = start + hover.mark.start..start + hover.mark.end;
            }
            style
        }));
        self.pieces.extend(cell.pieces.into_iter().map(|mut piece| {
            for (_, style) in &mut piece.styles {
                *style += styles;
            }
            piece
        }));
        self.cells.extend(cell.cells.into_iter().map(|mut cell| {
            cell.range = start + cell.range.start..start + cell.range.end;
            cell.style += styles;
            if let CellKind::Widget { index, .. } = &mut cell.kind {
                *index += widgets;
            }
            cell.piece = cell.piece.map(|piece| pieces + piece);
            cell
        }));
        self.fragments
            .extend(cell.fragments.into_iter().map(|fragment| Fragment {
                piece: pieces + fragment.piece,
                ..fragment
            }));
        self.rows.extend(cell.rows.into_iter().map(|row| Row {
            cells: cells + row.cells.start..cells + row.cells.end,
            fragments: fragments + row.fragments.start..fragments + row.fragments.end,
            ..row
        }));
        self.widgets.extend(cell.widgets);
        self.height = self.height.max(cell.height);
    }

    /// The cell of a table that a caret at `offset` is drawn in.
    fn column_at(&self, offset: usize) -> Option<&Column> {
        let index = self
            .columns
            .partition_point(|column| column.range.end < offset);
        self.columns
            .get(index.min(self.columns.len().saturating_sub(1)))
    }

    /// The rows above and below `row` that belong to the same paragraph.
    pub fn rows_around(&self, row: usize) -> Range<usize> {
        let mut columns = self.columns.iter();
        columns
            .find(|column| column.rows.contains(&row))
            .map_or(0..self.rows.len(), |column| column.rows.clone())
    }

    /// The rows of the paragraph nearest to `x`.
    pub fn rows_at(&self, x: Pixels) -> Range<usize> {
        let distance = |column: &&Column| distance(&column.x, x);
        let mut columns = self.columns.iter();
        let first = columns.next();
        let nearest = first.map(|first| {
            columns.fold(first, |nearest, column| {
                if distance(&column) < distance(&nearest) {
                    column
                } else {
                    nearest
                }
            })
        });
        nearest.map_or(0..self.rows.len(), |column| column.rows.clone())
    }

    /// Where the paragraph that has `row` starts and ends.
    fn range_around(&self, row: usize) -> Range<usize> {
        let mut columns = self.columns.iter();
        columns
            .find(|column| column.rows.contains(&row))
            .map_or(0..self.len, |column| column.range.clone())
    }

    pub fn row_cells(&self, row: &Row) -> &[Cell] {
        &self.cells[row.cells.clone()]
    }

    /// The character whose cell a point is in.
    pub fn character_at(&self, position: Point<Pixels>) -> Option<Range<usize>> {
        self.text_cell_at(position).map(|cell| cell.range.clone())
    }

    /// The offset of the character that a point is on, and the row that has it. A widget that takes
    /// no text itself stands for the text before it.
    pub fn place_at(&self, position: Point<Pixels>) -> Option<(usize, &Row)> {
        let mut rows = self.rows.iter();
        let row = rows.find(|row| (row.top..row.top + row.height).contains(&position.y))?;
        let mut cells = self.row_cells(row).iter();
        let cell = cells.find(|cell| cell.x.contains(&position.x))?;
        let offset = match cell.is_widget() && cell.range.is_empty() {
            true => cell.range.start.saturating_sub(1),
            false => cell.range.start,
        };
        Some((offset, row))
    }

    /// The left and the right edge of what a row shows of a part of the text.
    pub fn extent_in_row(&self, row: &Row, range: &Range<usize>) -> Option<Range<Pixels>> {
        let cells = self.row_cells(row).iter();
        let cells =
            cells.filter(|cell| range.start <= cell.range.start && cell.range.end <= range.end);
        cells
            .map(|cell| cell.x.clone())
            .reduce(|all, cell| all.start.min(cell.start)..all.end.max(cell.end))
    }

    /// The mark under a point, if it looks different there.
    pub fn pointed_mark(&self, position: Point<Pixels>) -> Option<Range<usize>> {
        self.styles.iter().find(|style| style.hover.is_some())?;
        let style = &self.styles[self.text_cell_at(position)?.style];
        style.hover.as_ref().map(|hover| hover.mark.clone())
    }

    fn text_cell_at(&self, position: Point<Pixels>) -> Option<&Cell> {
        let rows = self.rows.iter();
        rows.filter(|row| (row.top..row.top + row.height).contains(&position.y))
            .flat_map(|row| self.row_cells(row))
            .find(|cell| cell.x.contains(&position.x))
            .filter(|cell| matches!(cell.kind, CellKind::Text | CellKind::Space))
    }

    /// Where the text of the first row stands. A widget that fills the row counts as text at its top.
    pub fn first_baseline(&self) -> Pixels {
        let row = &self.rows[0];
        let is_block = self.row_widget_slot(0) == Some(WidgetSlot::Block);
        row.top
            + if is_block {
                self.styles[0].above
            } else {
                row.baseline
            }
    }

    /// Half way up the small letters of the first row.
    pub fn first_row_middle(&self) -> Pixels {
        self.first_baseline() - self.styles[0].ascent * 0.35
    }

    /// How far the rows reach to the left and to the right, padding included.
    pub fn extent(&self) -> Range<Pixels> {
        let padding: Pixels = self.line_styles.iter().map(|line| line.padding.right).sum();
        self.rows
            .iter()
            .fold(Pixels::ZERO..Pixels::ZERO, |extent, row| {
                extent.start.min(row.x.start)..extent.end.max(row.x.end + padding)
            })
    }

    /// The slot of the widget that fills a row.
    pub fn row_widget_slot(&self, row: usize) -> Option<WidgetSlot> {
        match self.row_cells(&self.rows[row]) {
            [
                Cell {
                    kind: CellKind::Widget { slot, .. },
                    ..
                },
            ] => Some(*slot),
            _ => None,
        }
    }

    /// The cell a caret is drawn against, and on which edge.
    fn caret_cell(&self, offset: usize, affinity: Bias) -> Option<(usize, Edge)> {
        let column = self.column_at(offset);
        let cells = column.map_or(0..self.cells.len(), |column| {
            let rows = &self.rows[column.rows.clone()];
            let start = rows.first().map_or(0, |row| row.cells.start);
            start..rows.last().map_or(start, |row| row.cells.end)
        });
        let offset = column.map_or(offset, |column| {
            offset.clamp(column.range.start, column.range.end)
        });
        let next =
            cells.start + self.cells[cells.clone()].partition_point(|cell| cell.is_before(offset));
        let previous = next.checked_sub(1).filter(|index| cells.contains(index));
        let next = cells.contains(&next).then_some(next);
        let ends_here = previous.filter(|index| self.cells[*index].range.end == offset);
        let starts_here = next.filter(|index| self.cells[*index].range.start == offset);
        let trailing = |index| (index, Edge::Trailing);
        let leading = |index| (index, Edge::Leading);
        match (ends_here, starts_here, affinity) {
            (Some(previous), Some(_), Bias::Left) | (Some(previous), None, _) => {
                Some(trailing(previous))
            }
            (_, Some(next), _) => Some(leading(next)),
            (None, None, _) => next.map(leading).or(previous.map(trailing)),
        }
    }

    fn row_of_cell(&self, cell: usize) -> usize {
        self.rows
            .partition_point(|row| row.cells.end <= cell)
            .min(self.rows.len() - 1)
    }

    pub fn caret(&self, offset: usize, affinity: Bias) -> Caret {
        let Some((index, edge)) = self.caret_cell(offset, affinity) else {
            let column = self.column_at(offset);
            let row = column.map_or(0, |column| column.rows.start);
            let style = column.map_or(0, |column| column.style);
            return self.caret_in_row(row, self.rows[row].x.start, &self.styles[style]);
        };
        let cell = &self.cells[index];
        let x = match edge {
            Edge::Leading => cell.leading(),
            Edge::Trailing => cell.trailing(),
        };
        let row = self.row_of_cell(index);
        if let CellKind::Widget {
            slot: WidgetSlot::Block,
            ..
        } = cell.kind
        {
            let Row { top, height, .. } = self.rows[row];
            return Caret {
                row,
                x,
                top,
                height,
            };
        }
        self.caret_in_row(row, x, &self.styles[cell.style])
    }

    fn caret_in_row(&self, row: usize, x: Pixels, style: &RunStyle) -> Caret {
        Caret {
            row,
            x,
            top: self.rows[row].top + self.rows[row].baseline - style.ascent,
            height: style.ascent + style.descent,
        }
    }

    /// The caret position nearest to a point.
    pub fn offset_at(&self, position: Point<Pixels>) -> (usize, Bias) {
        let rows = self.rows_at(position.x);
        let row = self.rows[rows.clone()]
            .partition_point(|row| row.top + row.height <= position.y)
            .min(rows.len() - 1);
        self.offset_in_row(rows.start + row, position.x)
    }

    /// The caret position on a row nearest to `x`.
    pub fn offset_in_row(&self, row: usize, x: Pixels) -> (usize, Bias) {
        let cells = self.row_cells(&self.rows[row]);
        let paragraph = self.range_around(row);
        let distance = |cell: &Cell| distance(&cell.x, x);
        let nearest = cells
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| f32::from(distance(a)).total_cmp(&f32::from(distance(b))));
        let Some((index, cell)) = nearest else {
            return (paragraph.start, Bias::Right);
        };
        let is_left_half = x < (cell.x.start + cell.x.end) / 2.;
        if is_left_half != cell.level.is_rtl() {
            return (cell.range.start, Bias::Right);
        }
        let is_past_line = row + 1 == self.rows_around(row).end
            && index + 1 == cells.len()
            && distance(cell) > Pixels::ZERO;
        if is_past_line {
            (paragraph.end, Bias::Left)
        } else {
            (cell.range.end, Bias::Left)
        }
    }

    pub fn row_start(&self, row: usize) -> (usize, Bias) {
        match self.row_cells(&self.rows[row]).first() {
            Some(cell) => (cell.range.start, Bias::Right),
            None => (self.range_around(row).start, Bias::Right),
        }
    }

    /// Where the rows after the first one start. A row of a table has none, because its cells wrap
    /// next to each other.
    pub fn wrapped_row_starts(&self) -> Vec<usize> {
        if !self.columns.is_empty() {
            return Vec::new();
        }
        let rows = 1..self.rows.len();
        rows.map(|row| self.row_start(row).0).collect()
    }

    pub fn row_end(&self, row: usize) -> (usize, Bias) {
        match self.row_cells(&self.rows[row]).last() {
            Some(cell) if row + 1 < self.rows_around(row).end => (cell.range.end, Bias::Left),
            _ => (self.range_around(row).end, Bias::Left),
        }
    }

    /// The caret position one character to the left or right on the screen. `None` at the edge of
    /// the row.
    pub fn step(
        &self,
        offset: usize,
        affinity: Bias,
        direction: HorizontalDirection,
    ) -> Option<(usize, Bias)> {
        let (index, edge) = self.caret_cell(offset, affinity)?;
        let row = &self.rows[self.row_of_cell(index)];
        let mut order = row
            .cells
            .clone()
            .filter(|cell| *cell == index || self.cells[*cell].width() > Pixels::ZERO)
            .collect::<Vec<_>>();
        order.sort_by(|a, b| {
            f32::from(self.cells[*a].x.start).total_cmp(&f32::from(self.cells[*b].x.start))
        });
        let position = order.iter().position(|cell| *cell == index)?;
        let is_on_right_side = match edge {
            Edge::Leading => self.cells[index].level.is_rtl(),
            Edge::Trailing => !self.cells[index].level.is_rtl(),
        };
        let crossed = match (direction, is_on_right_side) {
            (HorizontalDirection::Right, true) => position + 1,
            (HorizontalDirection::Right, false) | (HorizontalDirection::Left, true) => position,
            (HorizontalDirection::Left, false) => position.checked_sub(1)?,
        };
        let cell = &self.cells[*order.get(crossed)?];
        let moves_forward = (direction == HorizontalDirection::Right) != cell.level.is_rtl();
        Some(if moves_forward {
            (cell.range.end, Bias::Left)
        } else {
            (cell.range.start, Bias::Right)
        })
    }

    /// The areas that a selected range covers. A selection that `starts_before` the line or ends
    /// after it also covers the space around the text on that side, padding included.
    pub fn selection_bounds(
        &self,
        selected: Range<usize>,
        starts_before: bool,
    ) -> Vec<Bounds<Pixels>> {
        if !self.columns.is_empty() {
            return self.selection_bounds_in_table(&selected);
        }
        let mut bounds = Vec::<Bounds<Pixels>>::new();
        for (index, row) in self.rows.iter().enumerate() {
            let is_first = index == 0;
            let is_last = index + 1 == self.rows.len();
            let row_range = self.row_start(index).0..self.row_end(index).0;
            if selected.start > row_range.end || selected.end < row_range.start {
                continue;
            }
            // The place where a line wraps is the end of one row and the start of the next.
            if !is_last && selected.start == row_range.end
                || !is_first && selected.end == row_range.start
            {
                continue;
            }
            let enters = if is_first {
                starts_before
            } else {
                selected.start < row_range.start
            };
            let leaves = if is_last {
                selected.end > self.len
            } else {
                selected.end > row_range.end
            };
            let top = if enters && is_first {
                Pixels::ZERO
            } else {
                row.top
            };
            let bottom = if leaves && is_last {
                self.height
            } else {
                row.top + row.height
            };
            let first = bounds.len();
            let mut push = |x: Range<Pixels>| {
                let area = Bounds::from_corners(point(x.start, top), point(x.end, bottom));
                match bounds[first..].last_mut() {
                    Some(last) if (area.left() - last.right()).abs() < px(0.5) => {
                        last.size.width = area.right() - last.left();
                    }
                    _ => bounds.push(area),
                }
            };
            let column = self.text_box.left()..self.text_box.right().max(row.x.end);
            if enters && leaves {
                push(column);
                continue;
            }
            let (fills_left, fills_right) = if self.is_rtl() {
                (leaves, enters)
            } else {
                (enters, leaves)
            };
            if fills_left {
                push(column.start..row.x.start);
            }
            for cell in self.row_cells(row) {
                let is_selected = if cell.range.is_empty() {
                    selected.start < cell.range.start && cell.range.end < selected.end
                } else {
                    selected.start < cell.range.end && cell.range.start < selected.end
                };
                if is_selected && cell.width() > Pixels::ZERO {
                    push(cell.x.clone());
                }
            }
            if fills_right {
                push(row.x.end..column.end);
            }
        }
        bounds.retain(|bounds| bounds.size.width > Pixels::ZERO);
        bounds
    }

    /// The whole cell of a table with the text at `range`.
    pub fn table_cell_bounds(&self, range: &Range<usize>) -> Option<Bounds<Pixels>> {
        let column = self.columns.iter().find(|column| column.range == *range)?;
        Some(Bounds::from_corners(
            point(column.x.start, Pixels::ZERO),
            point(column.x.end, self.height),
        ))
    }

    /// A cell that is selected with something outside of it is covered as a whole.
    fn selection_bounds_in_table(&self, selected: &Range<usize>) -> Vec<Bounds<Pixels>> {
        let mut bounds = Vec::<Bounds<Pixels>>::new();
        for column in &self.columns {
            let is_whole = selected.start <= column.range.start
                && column.range.end <= selected.end
                && *selected != column.range;
            if is_whole {
                bounds.push(Bounds::from_corners(
                    point(column.x.start, Pixels::ZERO),
                    point(column.x.end, self.height),
                ));
                continue;
            }
            for row in &self.rows[column.rows.clone()] {
                let cells = self.row_cells(row).iter().filter(|cell| {
                    selected.start < cell.range.end && cell.range.start < selected.end
                });
                let first = bounds.len();
                for cell in cells {
                    match bounds[first..].last_mut() {
                        Some(last) if (cell.x.start - last.right()).abs() < px(0.5) => {
                            last.size.width = cell.x.end - last.left();
                        }
                        _ => bounds.push(Bounds::from_corners(
                            point(cell.x.start, row.top),
                            point(cell.x.end, row.top + row.height),
                        )),
                    }
                }
            }
        }
        bounds.retain(|bounds| bounds.size.width > Pixels::ZERO);
        bounds
    }
}

fn distance(range: &Range<Pixels>, x: Pixels) -> Pixels {
    if x < range.start {
        range.start - x
    } else {
        (x - range.end).max(Pixels::ZERO)
    }
}
