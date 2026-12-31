//! Lines that are drawn as the rows of a table, and edits that leave the table whole.

use crate::{
    change::{Bias, ChangeSet, EditError},
    decoration::{DecorationKind, MarkStyle, Replacement, TableStyle},
    display::{Display, LayerId, WidgetId, WidgetSizes},
    height_map::HeightMap,
    line_layout::{measure_cells, table_space},
    selection::{Selection, Selections},
    view::Editor,
};
use gpui::{Context, Pixels, Refineable, Size, TextStyle, WindowTextSystem, px};
use rustc_hash::FxHashMap;
use smallvec::SmallVec;
use std::{ops::Range, rc::Rc, sync::Arc};

/// Rows beyond this many have no say in how wide the columns are.
const MAX_MEASURED_ROWS: usize = 1000;
/// How many cells are measured in one frame. The rest waits for the next ones.
const MEASURED_CELLS: usize = 80;
/// How many rows of each column are measured first when a large table comes into view.
const WIDEST_ROWS: usize = 2;

pub(crate) type FitCell = Rc<dyn Fn(&CellEdit) -> Option<(Range<usize>, String)>>;
pub(crate) type Edits = Vec<(Range<usize>, Arc<str>)>;

/// An edit inside of one cell.
#[derive(Clone, Debug)]
pub struct CellEdit<'a> {
    /// The line with the cell, before the edit.
    pub line: &'a str,
    /// Where the cell is in `line`: everything between its separators.
    pub cell: Range<usize>,
    /// What is replaced, in `line`.
    pub range: Range<usize>,
    pub text: &'a str,
}

/// A line that is drawn as a row of cells.
#[derive(Clone, Debug)]
pub(crate) struct TableRow {
    pub style: Arc<TableStyle>,
    pub layer: LayerId,
    /// The whole table.
    pub table: Range<usize>,
    pub line: Range<usize>,
    pub cells: SmallVec<[CellText; 8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CellText {
    /// Everything between the separators.
    pub source: Range<usize>,
    /// What is shown: the source without the blanks around it, and with those between the text and
    /// the caret.
    pub text: Range<usize>,
}

impl CellText {
    fn new(display: &Display, source: Range<usize>) -> Self {
        let slice = display.text.slice(source.clone());
        let is_blank = |character: char| matches!(character, ' ' | '\t');
        let trimmed = slice.trim_start_matches(is_blank);
        let mut text = if trimmed.is_empty() {
            let start = source.start + slice.len().min(1);
            start..start
        } else {
            let start = source.end - trimmed.len();
            start..start + trimmed.trim_end_matches(is_blank).len()
        };
        let revealing = display.revealing.iter().flat_map(Selections::iter);
        for caret in revealing.filter(Selection::is_caret) {
            if source.start < caret.head && caret.head <= source.end {
                text.start = text.start.min(caret.head);
                text.end = text.end.max(caret.head);
            }
        }
        Self { source, text }
    }

    /// Whether a caret can be at `offset`.
    fn holds(&self, offset: usize) -> bool {
        let start = self.text.start.min(self.source.start + 1);
        start <= offset && offset <= self.source.end
    }
}

impl TableRow {
    /// The text before the table on its first line, such as the marker of a list item.
    pub fn prefix(&self) -> Range<usize> {
        self.line.start..self.table.start.max(self.line.start)
    }

    pub fn is_first(&self) -> bool {
        self.line.start <= self.table.start
    }

    pub fn is_last(&self) -> bool {
        self.table.end <= self.line.end
    }

    /// The text of the line that is not in a cell.
    fn gaps(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        let starts = std::iter::once(self.prefix().end);
        let starts = starts.chain(self.cells.iter().map(|cell| cell.text.end));
        let ends = self.cells.iter().map(|cell| cell.text.start);
        starts
            .zip(ends.chain([self.line.end]))
            .map(|(start, end)| start..end)
            .filter(|gap| !gap.is_empty())
    }

    fn cell_at(&self, offset: usize) -> Option<&CellText> {
        self.cells.iter().find(|cell| cell.holds(offset))
    }

    /// The place for a caret that is nearest to `offset`, on the side that it moves to.
    fn seat(&self, offset: usize, is_forward: bool) -> usize {
        if offset < self.prefix().end || self.cell_at(offset).is_some() {
            return offset;
        }
        let next = self.cells.iter().find(|cell| cell.text.start >= offset);
        let previous = self.cells.iter().rfind(|cell| cell.text.end <= offset);
        let next = next.map(|cell| cell.text.start);
        let previous = previous.map(|cell| cell.text.end);
        let found = if is_forward {
            next.or(previous)
        } else {
            previous.or(next)
        };
        found.unwrap_or(offset)
    }
}

impl Display {
    pub fn has_tables(&self) -> bool {
        !self.is_source
            && self
                .layers
                .iter()
                .any(|layer| layer.decorations.has_tables())
    }

    /// The cells of a row of the text, when it is drawn as part of a table.
    pub fn table_row(&self, row: usize) -> Option<TableRow> {
        if !self.has_tables() || row < self.first_row() || row >= self.text.line_count() {
            return None;
        }
        let line = self.text.line_range(row);
        let mut table = None;
        let mut sources = SmallVec::<[(LayerId, Range<usize>); 8]>::new();
        for decoration in self.active(line.clone()) {
            match decoration.kind {
                DecorationKind::Table(style) => {
                    table = Some((style.clone(), decoration.layer, decoration.range));
                }
                DecorationKind::Cell
                    if line.start <= decoration.range.start && decoration.range.end <= line.end =>
                {
                    sources.push((decoration.layer, decoration.range));
                }
                _ => {}
            }
        }
        let (style, layer, table) = table?;
        let mut cells = SmallVec::<[CellText; 8]>::new();
        for (_, source) in sources.into_iter().filter(|source| source.0 == layer) {
            if cells
                .last()
                .is_none_or(|last| last.source.end <= source.start)
            {
                cells.push(CellText::new(self, source));
            }
        }
        (!cells.is_empty()).then_some(TableRow {
            style,
            layer,
            table,
            line,
            cells,
        })
    }

    /// The cells that show the blanks around a caret.
    pub fn shown_blanks(&self) -> Vec<Range<usize>> {
        if !self.has_tables() {
            return Vec::new();
        }
        let carets = self.revealing.iter().flat_map(Selections::iter);
        carets
            .filter(|caret| caret.is_caret() && caret.head <= self.text.len())
            .filter_map(|caret| {
                let row = self.table_row(self.text.row_at(caret.head))?;
                let cell = row.cell_at(caret.head)?;
                (cell.text.start == caret.head || cell.text.end == caret.head)
                    .then(|| cell.text.clone())
            })
            .collect()
    }

    /// What is between the cells of the lines that `range` touches.
    pub fn table_gaps(&self, range: &Range<usize>) -> Vec<(LayerId, Range<usize>, Range<usize>)> {
        if !self.has_tables() {
            return Vec::new();
        }
        let rows = self.text.row_at(range.start)..self.text.row_at(range.end) + 1;
        let mut gaps = Vec::new();
        for row in rows.filter_map(|row| self.table_row(row)) {
            gaps.extend(row.gaps().map(|gap| (row.layer, gap, row.line.clone())));
        }
        gaps
    }

    /// Where a caret goes that is put at `offset`, coming from `from`. Between the cells of a table
    /// there is no place for one.
    pub fn seat(&self, offset: usize, from: usize) -> usize {
        if !self.has_tables() {
            return offset;
        }
        let is_forward = from < offset;
        if let Some(row) = self.table_row(self.text.row_at(offset)) {
            return row.seat(offset, is_forward);
        }
        let mut gaps = self
            .active(offset..offset)
            .filter(|decoration| {
                matches!(decoration.kind, DecorationKind::Replace(Replacement::Gap))
            })
            .map(|decoration| decoration.range);
        let Some(gap) = gaps.find(|gap| gap.start < offset && offset <= gap.end) else {
            return offset;
        };
        let after = self.text.row_at(gap.end) + 1;
        let next = self.table_row(after).filter(|_| is_forward);
        match next {
            Some(row) => row.seat(row.line.start, true),
            None => {
                let row = self.table_row(self.text.row_at(gap.start));
                row.map_or(offset, |row| row.seat(row.line.end, false))
            }
        }
    }

    /// Cuts what a key deletes around `caret` at the edges of its cell. From outside of a table it
    /// does not reach into a row.
    pub fn keep_in_cell(&self, caret: usize, range: Range<usize>) -> Range<usize> {
        if !self.has_tables() || range.is_empty() {
            return range;
        }
        let row_at = |offset: usize| self.table_row(self.text.row_at(offset));
        if let Some(row) = row_at(caret) {
            return match row.cell_at(caret) {
                Some(cell) => {
                    let start = range.start.max(cell.text.start);
                    start..range.end.min(cell.text.end).max(start)
                }
                None => range,
            };
        }
        let start = row_at(range.start).map_or(range.start, |row| row.line.end);
        let end = row_at(range.end).map_or(range.end, |row| row.line.start);
        start.min(caret)..end.max(caret)
    }

    /// Whether the next step from `offset` leads out of a cell.
    pub fn is_at_cell_edge(&self, offset: usize, is_forward: bool) -> bool {
        if !self.has_tables() {
            return false;
        }
        let unit = if is_forward {
            self.unit_after(offset)
        } else {
            self.unit_before(offset)
        };
        let row = self.table_row(self.text.row_at(offset));
        let cell = row.as_ref().and_then(|row| row.cell_at(offset));
        cell.is_some_and(|cell| {
            unit.is_none_or(|unit| unit.start < cell.text.start || cell.text.end < unit.end)
        })
    }

    /// Where a caret goes from the edge of a cell: to the next cell, or out of the table.
    pub fn leave_cell(&self, offset: usize, is_forward: bool) -> Option<usize> {
        let row = self.text.row_at(offset);
        let cells = self.table_row(row)?;
        if is_forward {
            let next = cells.cells.iter().find(|cell| cell.text.start > offset);
            if let Some(next) = next {
                return Some(next.text.start);
            }
            let below = self.line_at(row).rows.end;
            if below >= self.text.line_count() {
                return Some(offset);
            }
            let start = self.text.line_start(below);
            return Some(
                self.table_row(below)
                    .map_or(start, |row| row.seat(start, true)),
            );
        }
        let previous = cells.cells.iter().rfind(|cell| cell.source.end < offset);
        if let Some(previous) = previous {
            return Some(previous.text.end);
        }
        if !cells.prefix().is_empty() {
            return Some(cells.prefix().end);
        }
        if row <= self.first_row() {
            return Some(offset);
        }
        let above = self.line_at(row - 1).rows.start;
        let end = self.text.line_range(above).end;
        Some(
            self.table_row(above)
                .map_or(self.text.line_range(row - 1).end, |row| {
                    row.seat(end, false)
                }),
        )
    }

    /// How wide the columns of the table around `row` are, padding included. Rows that were not
    /// measured before are added to `measured`.
    ///
    /// A large table is measured over several frames. The first one estimates which rows are the
    /// widest and measures those, so that the columns seldom grow afterwards.
    pub fn column_widths(
        &self,
        row: &TableRow,
        heights: &HeightMap,
        sizes: &WidgetSizes,
        text_system: &WindowTextSystem,
        measured: &mut Measured,
    ) -> Arc<[Pixels]> {
        let first = self.text.row_at(row.table.start.min(row.line.start));
        let last = self.text.row_at(row.table.end.max(row.line.start));
        let mut rows = first..(last + 1).min(first + MAX_MEASURED_ROWS);
        let padding = row.style.padding.left + row.style.padding.right + px(1.);
        let mut widths = vec![row.style.min_column_width; row.style.columns.len()];
        let mut widen = |cells: &CellWidths| {
            for (column, width) in cells.widths.iter().enumerate() {
                let width = (width.ceil() + padding).max(row.style.min_column_width);
                match widths.get_mut(column) {
                    Some(widest) => *widest = (*widest).max(width),
                    None => widths.push(width),
                }
            }
        };
        let mut unknown = Vec::new();
        let mut has_widest = false;
        for index in rows.clone() {
            let known = heights.row(index).and_then(|row| row.cells.as_deref());
            has_widest |= known.is_some_and(|cells| cells.is_widest);
            match known {
                Some(cells) if cells.are_valid(sizes) => widen(cells),
                outdated => unknown.push((index, outdated)),
            }
        }
        let current = self.text.row_at(row.line.start);
        let below = unknown.partition_point(|(index, _)| *index < current);
        unknown.rotate_left(below);
        let mut measure = |index: usize, is_widest: bool| {
            let row = self.table_row(index);
            let cells = row.map(|row| measure_cells(self, &row, sizes, text_system));
            let mut cells = cells.unwrap_or_default();
            cells.is_widest = is_widest;
            widen(&cells);
            let count = cells.widths.len();
            measured.rows.push((index, Arc::new(cells)));
            count
        };
        let mut left = MEASURED_CELLS;
        let mut waiting = unknown.into_iter();
        while left > 0
            && let Some((index, outdated)) = waiting.next()
        {
            let is_widest = outdated.is_some_and(|cells| cells.is_widest);
            left = left.saturating_sub(measure(index, is_widest).max(1));
        }
        measured.is_unfinished |= waiting.len() > 0;
        if waiting.len() > 0 && !has_widest {
            let rows = waiting.clone().map(|(index, _)| index);
            for index in self.widest_rows(rows, sizes, text_system) {
                measure(index, true);
            }
        }
        waiting.filter_map(|(_, outdated)| outdated).for_each(widen);
        let given = self.column_sizes.iter();
        let given = given.filter(|size| size.table == row.table.start);
        let mut is_given = vec![false; widths.len()];
        for size in given {
            if let Some(width) = widths.get_mut(size.column) {
                *width = size.width.max(row.style.min_column_width);
                is_given[size.column] = true;
            }
        }
        let top = rows.find_map(|index| self.table_row(index));
        if let Some(top) = top.filter(|_| self.wraps()) {
            let available = table_space(self, &top);
            limit_free(
                &mut widths,
                &is_given,
                row.style.min_column_width,
                available,
            );
        }
        widths.into()
    }

    /// The rows with the widest cells of each column, by an estimate that shapes no text.
    fn widest_rows(
        &self,
        rows: impl Iterator<Item = usize>,
        sizes: &WidgetSizes,
        text_system: &WindowTextSystem,
    ) -> Vec<usize> {
        let mut letters = LetterWidths::new(self, text_system);
        let mut columns = Vec::<SmallVec<[(Pixels, usize); WIDEST_ROWS]>>::new();
        for (index, row) in rows.filter_map(|index| Some((index, self.table_row(index)?))) {
            let widths = self.estimate_cells(&row, sizes, &mut letters);
            columns.resize_with(columns.len().max(widths.len()), SmallVec::new);
            for (widest, width) in columns.iter_mut().zip(widths) {
                let place = widest.partition_point(|(other, _)| *other >= width);
                if place < WIDEST_ROWS {
                    widest.truncate(WIDEST_ROWS - 1);
                    widest.insert(place.min(widest.len()), (width, index));
                }
            }
        }
        let rows = columns.iter().flatten().map(|(_, row)| *row);
        let mut rows = rows.collect::<Vec<_>>();
        rows.sort_unstable();
        rows.dedup();
        rows
    }

    fn estimate_cells(
        &self,
        row: &TableRow,
        sizes: &WidgetSizes,
        letters: &mut LetterWidths,
    ) -> SmallVec<[Pixels; 8]> {
        let cells = row.cells.iter().map(|cell| &cell.text);
        let mut widths = cells
            .clone()
            .map(|cell| letters.text(&self.text.slice(cell.clone())))
            .collect::<SmallVec<_>>();
        for decoration in self.active(row.line.clone()) {
            let range = &decoration.range;
            let Some((width, _)) = widths
                .iter_mut()
                .zip(cells.clone())
                .find(|(_, cell)| cell.start <= range.start && range.end <= cell.end)
            else {
                continue;
            };
            match decoration.kind {
                DecorationKind::Mark(style) => {
                    *width += letters.wider_by(style) * range.len() as f32;
                }
                DecorationKind::Replace(_) => {
                    *width -= letters.text(&self.text.slice(range.clone()));
                }
                _ => {}
            }
            if let Some(widget) = decoration.kind.widget() {
                let known = sizes.get(&(decoration.layer, widget.key().clone()));
                *width += known.map_or_else(|| widget.estimate().width, |size| size.width);
            }
        }
        widths
    }

    /// The tables that overlap or touch `range`, from the first separator to the end of the last
    /// line.
    fn tables(&self, range: Range<usize>) -> Vec<Range<usize>> {
        let mut tables = self
            .active(range)
            .filter(|decoration| matches!(decoration.kind, DecorationKind::Table(_)))
            .map(|decoration| {
                let end = self.text.row_at(decoration.range.end);
                decoration.range.start..self.text.line_range(end).end
            })
            .collect::<Vec<_>>();
        tables.sort_by_key(|table| table.start);
        tables.dedup();
        tables
    }

    fn is_line_start(&self, offset: usize) -> bool {
        self.text.line_start_before(offset) == offset
    }

    fn is_blank_row(&self, row: usize) -> bool {
        self.text.slice(self.text.line_range(row)).trim().is_empty()
    }

    /// Whether text typed at `offset` would become part of the table above it.
    pub fn is_below_table(&self, offset: usize) -> bool {
        let row = self.text.row_at(offset);
        self.has_tables()
            && row > self.first_row()
            && self.is_blank_row(row)
            && self.table_row(row).is_none()
            && self.table_row(self.line_at(row - 1).rows.start).is_some()
    }

    /// The parts of `range` that can be deleted while every table that is not deleted as a whole
    /// keeps its cells. Tells of each whether it is in a cell. In a table without pipes at the
    /// ends of its lines, only `is_selected` tells a block of cells from whole lines.
    fn editable_parts(&self, range: &Range<usize>, is_selected: bool) -> Vec<(Range<usize>, bool)> {
        let block = self.selected_columns(range);
        let mut parts = Vec::new();
        let mut at = range.start;
        let around = range.start.saturating_sub(2)..range.end + 2;
        for table in self.tables(around) {
            if range.start <= table.start && table.end <= range.end {
                continue;
            }
            if range.start < table.start {
                if range.end < table.start {
                    continue;
                }
                let row = self.text.row_at(table.start);
                let end = if self.is_line_start(table.start) && row > 0 {
                    let above = self.text.line_range(row - 1);
                    let is_whole = range.end == table.start && self.is_line_start(at);
                    if is_whole { table.start } else { above.end }
                } else {
                    table.start
                };
                if at < end {
                    parts.push((at..end, false));
                }
                at = table.start;
                if at == range.end {
                    continue;
                }
            }
            if at < table.end || range.is_empty() && at == table.end {
                at = self.parts_in_table(
                    &table,
                    at..range.end,
                    block.clone(),
                    is_selected,
                    &mut parts,
                );
            }
            if at >= table.end {
                at = self.start_below(&table, at, range.end);
            }
        }
        if at < range.end || range.is_empty() && at == range.start {
            parts.push((at..range.end, false));
        }
        parts
    }

    /// The columns that a selection from one cell of a table to another reaches over.
    fn selected_columns(&self, range: &Range<usize>) -> Option<Range<usize>> {
        if range.is_empty() || !self.has_tables() {
            return None;
        }
        let end_of = |offset: usize| {
            let row = self.table_row(self.text.row_at(offset))?;
            let column = row.cells.iter().position(|cell| cell.holds(offset))?;
            Some((row.table.start, row.line.start, column))
        };
        let (table, first_line, start) = end_of(range.start)?;
        let (last_table, last_line, end) = end_of(range.end)?;
        let is_block = table == last_table && (first_line, start) != (last_line, end);
        is_block.then(|| start.min(end)..start.max(end) + 1)
    }

    /// The cells in a row that are selected as part of a block. `None` when `range` selects text
    /// and not a block of cells.
    pub fn selected_cells(&self, range: &Range<usize>, row: usize) -> Option<Vec<Range<usize>>> {
        let columns = self.selected_columns(range)?;
        let rows = self.text.row_at(range.start)..=self.text.row_at(range.end);
        let Some(row) = rows.contains(&row).then(|| self.table_row(row)).flatten() else {
            return Some(Vec::new());
        };
        let cells = row
            .cells
            .into_iter()
            .skip(columns.start)
            .take(columns.len());
        Some(cells.map(|cell| cell.text).collect())
    }

    /// Adds the parts of `range` that are in `table` and returns where the rest starts.
    fn parts_in_table(
        &self,
        table: &Range<usize>,
        range: Range<usize>,
        block: Option<Range<usize>>,
        is_selected: bool,
        parts: &mut Vec<(Range<usize>, bool)>,
    ) -> usize {
        let first = self.text.row_at(range.start);
        let last = self.text.row_at(range.end.min(table.end));
        let body = self.line_at(self.text.row_at(table.start)).rows.end;
        let ends_with_row = self.is_line_start(range.end) || range.end >= table.end;
        let line_end = |offset: usize| self.text.line_range(self.text.row_at(offset)).end;
        let can_be_lines = block.is_none() || !is_selected;
        let is_rows_before_end = can_be_lines
            && first + 1 >= body
            && first < last
            && range.start == line_end(range.start)
            && range.end == line_end(range.end);
        if is_rows_before_end || first == last && self.is_shown_delimiter(first) {
            parts.push((range.start..range.end.min(table.end), false));
            return table.end.max(range.end) + usize::from(range.is_empty());
        }
        if can_be_lines && first >= body && self.is_line_start(range.start) && ends_with_row {
            let end = range.end.min(table.end);
            let below = self.text.row_at(table.end) + 1;
            if below < self.text.line_count() && range.end == self.text.line_range(below).start {
                parts.push((range.clone(), false));
                return range.end;
            }
            if range.start < end {
                parts.push((range.start..end, false));
                return table.end;
            }
        }
        if let Some(columns) = block {
            for row in (first..=last).filter_map(|row| self.table_row(row)) {
                let cells = row
                    .cells
                    .into_iter()
                    .skip(columns.start)
                    .take(columns.len());
                parts.extend(cells.map(|cell| (cell.text, true)));
            }
            return table.end;
        }
        for row in (first..=last).filter_map(|row| self.table_row(row)) {
            for cell in row.cells {
                let editable = cell.text.start.max(range.start)..cell.text.end.min(range.end);
                let is_caret = range.is_empty() && cell.holds(range.start);
                if is_caret {
                    parts.push((range.clone(), true));
                    break;
                }
                if editable.start < editable.end {
                    parts.push((editable, true));
                }
            }
        }
        if range.is_empty() {
            return table.end.max(range.end) + 1;
        }
        table.end
    }

    /// Whether a row of a table shows as plain text, as the one below the header does while the
    /// caret is in it.
    fn is_shown_delimiter(&self, row: usize) -> bool {
        let line = self.text.line_range(row);
        let is_hidden = self.active(line.clone()).any(|decoration| {
            matches!(decoration.kind, DecorationKind::Replace(Replacement::Gap))
                && decoration.range.start < line.start
        });
        self.table_row(row).is_none() && !is_hidden
    }

    /// Changes an edit by whole lines so that it leaves the rows of a table together. `None` when
    /// the edit is not one.
    fn fit_line_edit(&self, range: &Range<usize>, text: &str) -> Option<(Range<usize>, Arc<str>)> {
        let drawn = self.line_at(self.text.row_at(range.start));
        let row = self.table_row(drawn.rows.start)?;
        let line = self.text.line_range(self.text.row_at(range.start));
        if !range.is_empty() {
            return None;
        }
        if range.start == line.start && (text.trim().is_empty() && !text.contains('\n')) {
            return Some((range.clone(), text.into()));
        }
        let is_above = range.start == line.start && text.ends_with('\n');
        let is_below = range.start == line.end && text.starts_with(['\r', '\n']);
        if !is_above && !is_below {
            return None;
        }
        let at = if is_below {
            drawn.range.end
        } else {
            line.start
        };
        let is_outside = is_above && drawn.rows.start == self.text.row_at(row.table.start)
            || is_below && row.table.end <= at;
        if is_outside || !text.trim().is_empty() {
            return Some((at..at, text.into()));
        }
        let mut empty = " ".repeat(row.prefix().len());
        let mut from = row.prefix().end;
        for cell in &row.cells {
            empty.push_str(&self.text.slice(from..cell.source.start));
            empty.push_str("  ");
            from = cell.source.end;
        }
        empty.push_str(&self.text.slice(from..row.line.end));
        let line_break = text.trim_matches([' ', '\t']);
        let text = if is_above {
            empty + line_break
        } else {
            line_break.to_owned() + &empty
        };
        Some((at..at, text.into()))
    }

    /// Cuts an edit that goes from a cell to the edge of its line at the edge of the cell.
    fn keep_line_edit_in_cell(&self, range: Range<usize>) -> Range<usize> {
        let row = self.text.row_at(range.start);
        let Some(row) = self.table_row(row).filter(|_| !range.is_empty()) else {
            return range;
        };
        let cell = |offset: usize| row.cell_at(offset).filter(|_| offset <= row.line.end);
        match (cell(range.start), cell(range.end)) {
            (Some(cell), _) if range.end == row.line.end => {
                range.start.min(cell.text.end)..cell.text.end
            }
            (_, Some(cell)) if range.start == row.line.start => {
                cell.text.start..range.end.max(cell.text.start)
            }
            _ => range,
        }
    }

    /// Where a deletion below a table may start. Text right below it would become part of it, so
    /// a blank line stays between them.
    fn start_below(&self, table: &Range<usize>, start: usize, end: usize) -> usize {
        let row = self.text.row_at(table.end) + 1;
        if start >= end || row >= self.text.line_count() {
            return start;
        }
        let below = self.text.line_start(row);
        let is_kept = start <= below && self.is_blank_row(row) && end > below;
        let last = self.text.row_at(end);
        let rest = end..self.text.line_range(last).end.max(end);
        let joins_next = start == table.end && last + 1 < self.text.line_count();
        let leaves_text =
            !self.text.slice(rest).trim().is_empty() || joins_next && !self.is_blank_row(last + 1);
        if is_kept && leaves_text {
            let next = self.text.next_grapheme(self.text.line_range(row).end);
            next.min(end)
        } else if start == table.end && leaves_text {
            below.min(end)
        } else {
            start
        }
    }
}

/// Makes the columns fit whose width nobody chose, and all of them when that is not enough.
fn limit_free(widths: &mut [Pixels], is_given: &[bool], min: Pixels, available: Pixels) {
    let pick = |widths: &[Pixels], given: bool| {
        let columns = widths.iter().zip(is_given);
        let columns = columns.filter(|(_, is_given)| **is_given == given);
        columns.map(|(width, _)| *width).collect::<Vec<_>>()
    };
    let mut free = pick(widths, false);
    let left = available - pick(widths, true).into_iter().sum::<Pixels>();
    if left < min * free.len() as f32 {
        limit(widths, available);
        return;
    }
    limit(&mut free, left);
    let columns = widths.iter_mut().zip(is_given);
    let columns = columns.filter(|(_, is_given)| !**is_given);
    for ((width, _), free) in columns.zip(free) {
        *width = free;
    }
}

/// Cuts the widest columns down to one common width so that all of them fit.
fn limit(widths: &mut [Pixels], available: Pixels) {
    let mut sorted = widths.to_vec();
    sorted.sort_by(|a, b| f32::from(*a).total_cmp(&f32::from(*b)));
    let mut left = available;
    for (index, width) in sorted.iter().enumerate() {
        let share = left / (sorted.len() - index) as f32;
        if *width > share {
            for width in widths {
                *width = (*width).min(share);
            }
            return;
        }
        left -= *width;
    }
}

/// How wide the text of the cells of a row is when it does not wrap.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct CellWidths {
    pub widths: SmallVec<[Pixels; 8]>,
    /// The widgets in the cells, with the sizes that they had, if those were known.
    pub widgets: Vec<(WidgetId, Option<Size<Pixels>>)>,
    /// Whether the row was measured early because it seemed to be the widest of the table.
    pub is_widest: bool,
}

impl CellWidths {
    fn are_valid(&self, sizes: &WidgetSizes) -> bool {
        let mut widgets = self.widgets.iter();
        widgets.all(|(widget, size)| sizes.get(widget) == size.as_ref())
    }
}

/// What a frame learned about how wide the cells of its tables are.
#[derive(Default)]
pub(crate) struct Measured {
    pub rows: Vec<(usize, Arc<CellWidths>)>,
    /// Whether a table has rows that wait for the next frame.
    pub is_unfinished: bool,
}

/// The widths of the columns of the tables in a frame, by where the tables start.
#[derive(Default)]
pub(crate) struct ColumnWidths {
    tables: FxHashMap<usize, Arc<[Pixels]>>,
    pub measured: Measured,
}

impl ColumnWidths {
    pub fn of(
        &mut self,
        display: &Display,
        row: &TableRow,
        heights: &HeightMap,
        sizes: &WidgetSizes,
        text_system: &WindowTextSystem,
    ) -> Arc<[Pixels]> {
        if let Some(widths) = self.tables.get(&row.table.start) {
            return widths.clone();
        }
        let widths = display.column_widths(row, heights, sizes, text_system, &mut self.measured);
        self.tables.insert(row.table.start, widths.clone());
        widths
    }
}

/// About how wide letters are, without shaping the text that they are in.
struct LetterWidths<'a> {
    display: &'a Display,
    text_system: &'a WindowTextSystem,
    font_size: Pixels,
    ascii: [Option<Pixels>; 128],
    /// By how much a letter is wider in the style of a mark.
    marks: FxHashMap<*const MarkStyle, Pixels>,
}

impl<'a> LetterWidths<'a> {
    fn new(display: &'a Display, text_system: &'a WindowTextSystem) -> Self {
        Self {
            display,
            text_system,
            font_size: display.style.text.font_size.to_pixels(display.rem_size),
            ascii: [None; 128],
            marks: FxHashMap::default(),
        }
    }

    fn text(&mut self, text: &str) -> Pixels {
        text.chars().map(|letter| self.letter(letter)).sum()
    }

    fn letter(&mut self, letter: char) -> Pixels {
        match letter {
            '\0'..='\x7f' => {
                let known = &mut self.ascii[letter as usize];
                *known.get_or_insert_with(|| {
                    let style = &self.display.style.text;
                    width_in(self.display, self.text_system, style, letter)
                })
            }
            // Accents, joiners and variants, which are drawn on the letter before them.
            '\u{300}'..='\u{36f}' | '\u{200b}'..='\u{200f}' | '\u{fe00}'..='\u{fe0f}' => {
                Pixels::ZERO
            }
            '\u{80}'..='\u{10ff}' => self.letter('n'),
            '\u{1100}'..='\u{ffff}' => self.font_size,
            _ => self.font_size * 1.25,
        }
    }

    fn wider_by(&mut self, mark: &MarkStyle) -> Pixels {
        if let Some(known) = self.marks.get(&std::ptr::from_ref(mark)) {
            return *known;
        }
        let base = &self.display.style.text;
        let mut style = base.clone();
        style.refine(&mark.text);
        let sample = |style: &TextStyle| {
            let letters = "etaoin srhldcu".chars();
            let count = letters.clone().count() as f32;
            let widths = letters.map(|it| width_in(self.display, self.text_system, style, it));
            widths.sum::<Pixels>() / count
        };
        let wider = sample(&style) - sample(base);
        self.marks.insert(std::ptr::from_ref(mark), wider);
        wider
    }
}

fn width_in(
    display: &Display,
    text_system: &WindowTextSystem,
    style: &TextStyle,
    letter: char,
) -> Pixels {
    let font = text_system.resolve_font(&style.font());
    text_system.layout_width(font, style.font_size.to_pixels(display.rem_size), letter)
}

impl Editor {
    /// Sets how text is changed so that it stays in the cell of a table that it is typed or pasted
    /// into. `fit` gets every edit of a cell and answers what to replace in the line, and with what. `None` leaves the cell as it is.
    pub fn set_cell_edits(
        &mut self,
        fit: impl Fn(&CellEdit) -> Option<(Range<usize>, String)> + 'static,
    ) {
        self.fit_cell = Some(Rc::new(fit));
    }

    /// Splits edits so that they leave the tables whole that they do not replace. There is one list
    /// for every edit, and new text goes into its first part.
    pub(crate) fn fit_to_tables(&self, edits: Edits) -> Vec<Edits> {
        if !self.display.has_tables() {
            return edits.into_iter().map(|edit| vec![edit]).collect();
        }
        edits
            .into_iter()
            .map(|(range, text)| {
                let is_selected = self.selections.iter().any(|it| it.range() == range);
                self.fit_edit(range, &text, is_selected)
            })
            .collect()
    }

    /// Fits a change that does not come from typing, such as one of a mode or a replacement, to the
    /// tables: it leaves the cells and rows whole that it does not replace.
    pub fn fit_changes(
        &mut self,
        changes: &ChangeSet,
        cx: &mut Context<Self>,
    ) -> Result<ChangeSet, EditError> {
        self.sync(cx);
        if !self.display.has_tables() {
            return Ok(changes.clone());
        }
        let edits = changes.edits().iter().flat_map(|edit| {
            match self.display.fit_line_edit(&edit.range, &edit.text) {
                Some(edit) => vec![edit],
                None => {
                    let range = self.display.keep_line_edit_in_cell(edit.range.clone());
                    self.fit_edit(range, &edit.text, false)
                }
            }
        });
        ChangeSet::new(&self.display.text, edits.collect::<Vec<_>>())
    }

    fn fit_edit(&self, range: Range<usize>, text: &Arc<str>, is_selected: bool) -> Edits {
        let display = &self.display;
        let mut parts = display.editable_parts(&range, is_selected);
        if parts.is_empty() && !text.is_empty() {
            let caret = display.seat(range.start, range.start);
            let row = display.table_row(display.text.row_at(caret));
            if row.is_some_and(|row| row.cell_at(caret).is_some()) {
                parts.push((caret..caret, true));
            }
        }
        let texts = std::iter::once(text.clone()).chain(std::iter::repeat(Arc::from("")));
        let parts = parts.into_iter().zip(texts);
        parts
            .filter_map(|((range, is_cell), text)| {
                if is_cell {
                    self.fit_cell_edit(range, &text)
                } else {
                    Some((range, text))
                }
            })
            .collect()
    }

    fn fit_cell_edit(&self, range: Range<usize>, text: &str) -> Option<(Range<usize>, Arc<str>)> {
        let row = self
            .display
            .table_row(self.display.text.row_at(range.start))?;
        let cell = row.cell_at(range.start)?.source.clone();
        let line = row.line.start;
        let text = text.replace("\r\n", " ").replace(['\r', '\n'], " ");
        let Some(fit) = &self.fit_cell else {
            return Some((range, text.into()));
        };
        let (within, text) = fit(&CellEdit {
            line: &self.display.text.slice(row.line),
            cell: cell.start - line..cell.end - line,
            range: range.start - line..range.end - line,
            text: &text,
        })?;
        Some((line + within.start..line + within.end, text.into()))
    }

    /// Whether text that is typed in a line right below a table has to go into a line of its own to
    /// stay out of the table.
    pub(crate) fn needs_line_above(&self, range: &Range<usize>, text: &str) -> bool {
        range.is_empty()
            && !text.trim_start().is_empty()
            && !text.starts_with('|')
            && self.display.is_below_table(range.start)
    }

    /// Moves carets that are between two cells into one of them.
    pub(crate) fn seated(&self, selections: Selections) -> Selections {
        if self.is_reading || !self.display.has_tables() {
            return selections;
        }
        let from = self.selections.primary().head;
        let is_seated = selections.iter().all(|selection| {
            !selection.is_caret() || self.display.seat(selection.head, from) == selection.head
        });
        if is_seated {
            return selections;
        }
        selections.transform(|selection| {
            if selection.is_caret() {
                let head = self.display.seat(selection.head, from);
                let anchor = head;
                Selection {
                    anchor,
                    head,
                    ..selection
                }
            } else {
                selection
            }
        })
    }

    /// Whether one selection reaches from one cell of a table to another, which selects the block of
    /// cells between them and not the text.
    pub fn selects_cells(&self) -> bool {
        let range = self.selections.primary().range();
        self.selections.len() == 1 && self.display.selected_columns(&range).is_some()
    }

    /// Whether the caret is in the cell of a table.
    pub fn is_in_cell(&self) -> bool {
        let caret = self.selections.primary().head;
        let row = self.display.table_row(self.display.text.row_at(caret));
        row.is_some_and(|row| row.cell_at(caret).is_some())
    }

    /// The text of the cell with the only selection, unless that has all of it already.
    pub(crate) fn cell_to_select(&self) -> Option<Range<usize>> {
        let selected = self.selections.primary().range();
        let row = self.display.text.row_at(selected.start);
        let row = self.display.table_row(row)?;
        let cell = row.cell_at(selected.start)?;
        let source = self.display.text.slice(cell.source.clone());
        let start = cell.source.end - source.trim_start().len();
        let text = start..start + source.trim().len();
        let has_all = selected.start <= text.start && text.end <= selected.end;
        let is_in_cell = self.selections.len() == 1 && selected.end <= cell.source.end;
        (is_in_cell && !has_all).then_some(text)
    }

    /// Adds a line below a table that ends the text, so that the caret can leave it.
    pub(crate) fn leave_last_table(&mut self, cx: &mut Context<Self>) -> bool {
        let text = &self.display.text;
        let caret = self.selections.primary();
        let row = self.display.line_at(text.row_at(caret.head)).rows;
        let ends_text = self.selections.len() == 1 && caret.is_caret();
        if !ends_text || row.end < text.line_count() || !self.accepts_typing() || !self.is_in_cell()
        {
            return false;
        }
        let end = text.len();
        let line_break = self.buffer().read(cx).line_ending().as_str();
        let changes = crate::ChangeSet::new(text, [(end..end, line_break)]);
        let after = Selection::caret(end + line_break.len()).with_affinity(Bias::Right);
        crate::view::report(changes.and_then(|changes| self.apply(changes, after, cx)));
        true
    }
}
