//! What the pointer does to a table: grips that move rows and columns, buttons that add them, and
//! edges that make columns wider.

use crate::{
    change::{Bias, ChangeSet},
    selection::Selection,
    view::Editor,
    viewport::VisibleLine,
};
use gpui::{App, Bounds, Context, CursorStyle, Hsla, Pixels, Point, Window, fill, point, px, size};
use std::{ops::Range, rc::Rc};

const TOOL_SIZE: Pixels = px(16.);
const TOOL_GAP: Pixels = px(4.);
/// How far from a table and how far into it the pointer brings up a grip.
const REACH_OUTSIDE: Pixels = px(28.);
const REACH_INSIDE: Pixels = px(18.);
/// How near to the edge of a column a press changes its width. The text of the next column starts
/// at the edge.
const EDGE_REACH_BEFORE: Pixels = px(6.);
const EDGE_REACH_AFTER: Pixels = px(1.);
const MAX_COLUMN_WIDTH: Pixels = px(720.);
/// How far the mark of an empty cell reaches to the left of its text, and how far it stays inside of
/// its row.
const EMPTY_CELL_REACH: Pixels = px(4.);
const EMPTY_CELL_INSET: Pixels = px(4.);
/// How far the pointer moves before a press on a grip is a drag.
const DRAG_DISTANCE: Pixels = px(4.);

/// A change of a table that was made with the pointer. Rows count the lines of the table from its
/// first one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TableEdit {
    /// Where the table starts.
    pub table: usize,
    pub change: TableChange,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableChange {
    AddRow,
    AddColumn,
    MoveRow { from: usize, to: usize },
    MoveColumn { from: usize, to: usize },
}

pub(crate) type EditTable = Rc<dyn Fn(TableEdit, &mut App)>;

/// The width that someone gave to a column. It lasts as long as the editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColumnSize {
    pub table: usize,
    pub column: usize,
    pub width: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    /// The grip of a row, by its place in the table.
    Row(usize),
    Column(usize),
    AddRow,
    AddColumn,
    Edge(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ShownTool {
    table: usize,
    tool: Tool,
    /// Where a press uses the tool, relative to the text column.
    area: Bounds<Pixels>,
    is_under_pointer: bool,
}

struct ToolDrag {
    shown: ShownTool,
    origin: Point<Pixels>,
    has_moved: bool,
    /// The row or column that the dragged one takes the place of.
    target: Option<usize>,
    /// The width of the column before the drag, and the one that was given to it.
    width: Pixels,
    given_width: Option<Pixels>,
}

#[derive(Default)]
pub(crate) struct TableTools {
    edit: Option<EditTable>,
    shown: Option<ShownTool>,
    drag: Option<ToolDrag>,
    /// Whether the text changed after the last frame, whose lines are then in other places.
    is_frame_old: bool,
}

/// The part of a table that the last frame shows, relative to the text column.
struct ShownTable {
    start: usize,
    /// The rows by their place in the table.
    rows: Vec<(usize, Range<Pixels>)>,
    columns: Vec<Range<Pixels>>,
    /// Whether the last row of the table shows.
    has_end: bool,
}

impl ShownTable {
    fn bounds(&self) -> Option<Bounds<Pixels>> {
        let (_, first) = self.rows.first()?;
        let (_, last) = self.rows.last()?;
        Some(Bounds::from_corners(
            point(self.columns.first()?.start, first.start),
            point(self.columns.last()?.end, last.end),
        ))
    }

    fn tool_at(&self, position: Point<Pixels>) -> Option<ShownTool> {
        let bounds = self.bounds()?;
        let shown = |tool, area: Bounds<Pixels>| ShownTool {
            table: self.start,
            tool,
            area,
            is_under_pointer: area.contains(&position),
        };
        let is_beside = (bounds.top()..bounds.bottom()).contains(&position.y);
        let edge = self.columns.iter().position(|column| {
            let reach = column.end - EDGE_REACH_BEFORE..column.end + EDGE_REACH_AFTER;
            reach.contains(&position.x)
        });
        if let Some(column) = edge.filter(|_| is_beside) {
            let x = self.columns[column].end;
            return Some(shown(
                Tool::Edge(column),
                Bounds::from_corners(
                    point(x - EDGE_REACH_BEFORE, bounds.top()),
                    point(x + EDGE_REACH_AFTER, bounds.bottom()),
                ),
            ));
        }
        let after = TOOL_GAP + TOOL_SIZE + TOOL_GAP;
        if is_beside && (bounds.right()..bounds.right() + after).contains(&position.x) {
            let corner = point(bounds.right() + TOOL_GAP, bounds.top());
            let area = Bounds::new(corner, size(TOOL_SIZE, bounds.size.height));
            return Some(shown(Tool::AddColumn, area));
        }
        let is_across = (bounds.left() - REACH_OUTSIDE..bounds.right()).contains(&position.x);
        let is_below = (bounds.bottom()..bounds.bottom() + after).contains(&position.y);
        if self.has_end && is_across && is_below {
            // Beside the line below the table, so that a click there still reaches the text.
            let left = bounds.left() - TOOL_GAP - TOOL_SIZE;
            let corner = point(left, bounds.bottom() + TOOL_GAP);
            let area = Bounds::new(corner, size(TOOL_SIZE, TOOL_SIZE));
            return Some(shown(Tool::AddRow, area));
        }
        let near = |edge: Pixels| edge - REACH_OUTSIDE..edge + REACH_INSIDE;
        if near(bounds.left()).contains(&position.x)
            && let Some((row, y)) = self.rows.iter().find(|(_, y)| y.contains(&position.y))
            && *row > 0
        {
            let middle = (y.start + y.end) / 2.;
            let corner = point(
                bounds.left() - TOOL_GAP - TOOL_SIZE,
                middle - TOOL_SIZE / 2.,
            );
            let area = Bounds::new(corner, size(TOOL_SIZE, TOOL_SIZE));
            return Some(shown(Tool::Row(*row), area));
        }
        let has_header = self.rows.first().is_some_and(|(row, _)| *row == 0);
        if has_header && near(bounds.top()).contains(&position.y) {
            let columns = &self.columns;
            let column = columns.iter().position(|x| x.contains(&position.x))?;
            let x = &columns[column];
            let corner = point(
                (x.start + x.end - TOOL_SIZE) / 2.,
                bounds.top() - TOOL_GAP - TOOL_SIZE,
            );
            let area = Bounds::new(corner, size(TOOL_SIZE, TOOL_SIZE));
            return Some(shown(Tool::Column(column), area));
        }
        None
    }

    /// The row or column that `tool` is dropped on.
    fn target(&self, tool: Tool, position: Point<Pixels>) -> Option<usize> {
        match tool {
            Tool::Row(_) => {
                let mut rows = self.rows.iter().filter(|(row, _)| *row > 0);
                let under = rows.clone().find(|(_, y)| position.y < y.end);
                under.or_else(|| rows.next_back()).map(|(row, _)| *row)
            }
            Tool::Column(_) => {
                let mut columns = self.columns.iter();
                let under = columns.position(|x| position.x < x.end);
                Some(under.unwrap_or(self.columns.len().checked_sub(1)?))
            }
            _ => None,
        }
    }

    /// The line that shows where a dragged row or column goes.
    fn drop_line(&self, tool: Tool, target: usize) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds()?;
        let thickness = px(2.);
        match tool {
            Tool::Row(from) if from != target => {
                let (_, y) = self.rows.iter().find(|(row, _)| *row == target)?;
                let y = if target > from { y.end } else { y.start };
                let corner = point(bounds.left(), y - thickness / 2.);
                Some(Bounds::new(corner, size(bounds.size.width, thickness)))
            }
            Tool::Column(from) if from != target => {
                let x = self.columns.get(target)?;
                let x = if target > from { x.end } else { x.start };
                let corner = point(x - thickness / 2., bounds.top());
                Some(Bounds::new(corner, size(thickness, bounds.size.height)))
            }
            _ => None,
        }
    }
}

impl Editor {
    /// Shows grips and buttons at the table under the pointer. `edit` makes the changes that they
    /// ask for. It is called while the editor is not updated.
    pub fn on_table_edit(&mut self, edit: impl Fn(TableEdit, &mut App) + 'static) {
        self.table_tools.edit = Some(Rc::new(edit));
    }

    fn shown_tables(&self) -> Vec<ShownTable> {
        let is_usable = self.display.has_tables() && !self.table_tools.is_frame_old;
        let Some(frame) = self.frame.as_ref().filter(|_| is_usable) else {
            return Vec::new();
        };
        let text = &self.display.text;
        let mut tables = Vec::<ShownTable>::new();
        for line in &frame.lines {
            let Some(row) = self.display.table_row(line.span.rows.start) else {
                continue;
            };
            let start = row.table.start;
            if tables.last().is_none_or(|table| table.start != start) {
                tables.push(ShownTable {
                    start,
                    rows: Vec::new(),
                    columns: Vec::new(),
                    has_end: false,
                });
            }
            let Some(table) = tables.last_mut() else {
                continue;
            };
            let place = line.span.rows.start - text.row_at(start);
            let y = line.y..line.y + line.layout.height;
            table.rows.push((place, y));
            table.has_end |= row.is_last();
            let cells = row.cells.iter().filter_map(|cell| {
                let first = line.span.range.start;
                let bounds = line
                    .layout
                    .table_cell_bounds(&(cell.text.start - first..cell.text.end - first))?;
                Some(bounds.left()..bounds.right())
            });
            let columns = cells.collect::<Vec<_>>();
            if columns.len() > table.columns.len() {
                table.columns = columns;
            }
        }
        tables
    }

    /// Where the cells without text are in the table with the caret, relative to the text column.
    pub(crate) fn empty_cells(&self, lines: &[VisibleLine]) -> Vec<Bounds<Pixels>> {
        let text = &self.display.text;
        let caret = text.row_at(self.selections.primary().head);
        let Some(edited) = self.display.table_row(caret).map(|row| row.table) else {
            return Vec::new();
        };
        if !self.accepts_typing() {
            return Vec::new();
        }
        let mut areas = Vec::new();
        for line in lines {
            let row = self.display.table_row(line.span.rows.start);
            let Some(row) = row.filter(|row| row.table == edited) else {
                continue;
            };
            let first = line.span.range.start;
            let cells = row.cells.iter();
            let empty = cells.filter(|cell| text.slice(cell.source.clone()).trim().is_empty());
            areas.extend(empty.filter_map(|cell| {
                let cell = cell.text.start - first..cell.text.end - first;
                let mut area = line.layout.table_cell_bounds(&cell)?;
                area.origin += point(-EMPTY_CELL_REACH, line.y + EMPTY_CELL_INSET);
                area.size.width -= EMPTY_CELL_REACH;
                area.size.height -= EMPTY_CELL_INSET * 2.;
                Some(area)
            }));
        }
        areas
    }

    /// Adds a line below a table that ends the text when `position` is under it.
    pub(crate) fn press_below_last_table(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_below = self.table_position(position).is_some_and(|position| {
            let tables = self.shown_tables();
            let bounds = tables.last().and_then(ShownTable::bounds);
            bounds.is_some_and(|table| position.y > table.bottom())
        });
        let end = self.display.text.len();
        let last = self.display.text.row_at(end);
        if !is_below || self.display.table_row(last).is_none() {
            return false;
        }
        self.set_selections_without_scrolling(Selection::caret(end).into(), cx);
        self.leave_last_table(cx)
    }

    fn shown_table(&self, start: usize) -> Option<ShownTable> {
        let mut tables = self.shown_tables().into_iter();
        tables.find(|table| table.start == start)
    }

    fn table_position(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        Some(position - self.frame.as_ref()?.origin)
    }

    /// Shows the tool at the pointer, or goes on with a drag.
    pub(crate) fn hover_table(
        &mut self,
        position: Point<Pixels>,
        is_pressed: bool,
        cx: &mut Context<Self>,
    ) {
        if self.table_tools.edit.is_none() {
            return;
        }
        if self.table_tools.drag.is_some() {
            if is_pressed {
                self.drag_table_tool(position, cx);
            } else {
                self.cancel_table_drag(cx);
            }
            return;
        }
        let is_usable = !is_pressed
            && self.drag.is_none()
            && self.accepts_typing()
            && self.selections.iter().all(|selection| selection.is_caret());
        let bounds = self.frame.as_ref().map(|frame| frame.bounds);
        let is_inside = bounds.is_some_and(|bounds| bounds.contains(&position));
        let shown = self
            .table_position(position)
            .filter(|_| is_usable && is_inside)
            .and_then(|position| {
                let tables = self.shown_tables();
                tables.iter().find_map(|table| table.tool_at(position))
            });
        if self.table_tools.shown != shown {
            self.table_tools.shown = shown;
            cx.notify();
        }
    }

    pub(crate) fn table_cursor(&self) -> Option<CursorStyle> {
        let dragged = self.table_tools.drag.as_ref().map(|drag| &drag.shown);
        let is_dragged = dragged.is_some();
        let hovered = self.table_tools.shown.as_ref();
        let hovered = hovered.filter(|shown| shown.is_under_pointer);
        match dragged.or(hovered)?.tool {
            Tool::Edge(_) => Some(CursorStyle::ResizeColumn),
            Tool::Row(_) | Tool::Column(_) if is_dragged => Some(CursorStyle::ClosedHand),
            _ => Some(CursorStyle::Arrow),
        }
    }

    /// Whether a press is for a tool and not for the text.
    pub(crate) fn press_table_tool(
        &mut self,
        position: Point<Pixels>,
        click_count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.hover_table(position, false, cx);
        let Some(origin) = self.table_position(position) else {
            return false;
        };
        let shown = self.table_tools.shown.clone();
        let Some(shown) = shown.filter(|shown| shown.is_under_pointer) else {
            return false;
        };
        window.focus(&self.focus_handle, cx);
        self.finish_composition(cx);
        let mut width = Pixels::ZERO;
        let mut given_width = None;
        if let Tool::Edge(column) = shown.tool {
            let table = self.shown_table(shown.table);
            let bounds = table.and_then(|table| table.columns.get(column).cloned());
            width = bounds.map_or(width, |x| x.end - x.start);
            given_width = self.column_width(shown.table, column);
            if click_count > 1 {
                self.set_column_width(shown.table, column, None, cx);
                return true;
            }
        }
        self.table_tools.drag = Some(ToolDrag {
            shown,
            origin,
            has_moved: false,
            target: None,
            width,
            given_width,
        });
        cx.notify();
        true
    }

    fn drag_table_tool(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(position) = self.table_position(position) else {
            return;
        };
        let Some(drag) = &mut self.table_tools.drag else {
            return;
        };
        let moved = position - drag.origin;
        drag.has_moved |= moved.x.abs().max(moved.y.abs()) >= DRAG_DISTANCE;
        if !drag.has_moved {
            return;
        }
        let ShownTool { table, tool, .. } = drag.shown;
        if let Tool::Edge(column) = tool {
            let width = drag.width + moved.x;
            self.set_column_width(table, column, Some(width), cx);
            return;
        }
        let target = self
            .shown_table(table)
            .and_then(|table| table.target(tool, position));
        if let Some(drag) = &mut self.table_tools.drag {
            drag.target = target;
        }
        cx.notify();
    }

    /// Ends the use of a tool and returns what is left to do once the editor is not updated.
    pub(crate) fn release_table_tool(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<impl FnOnce(&mut App) + use<>> {
        let drag = self.table_tools.drag.take()?;
        self.table_tools.shown = None;
        cx.notify();
        let ShownTool {
            table, tool, area, ..
        } = drag.shown;
        let is_on_tool = area.contains(&self.table_position(position)?);
        let change = match (tool, drag.target) {
            (Tool::AddRow, _) if is_on_tool => TableChange::AddRow,
            (Tool::AddColumn, _) if is_on_tool => TableChange::AddColumn,
            (Tool::Row(from), Some(to)) if from != to => TableChange::MoveRow { from, to },
            (Tool::Column(from), Some(to)) if from != to => TableChange::MoveColumn { from, to },
            (Tool::Row(_) | Tool::Column(_), None) => {
                self.select_part(table, tool, cx);
                return None;
            }
            _ => return None,
        };
        let edit = self.table_tools.edit.clone()?;
        if let TableChange::MoveColumn { from, to } = change {
            let sizes = self.display.column_sizes.iter_mut();
            for size in sizes.filter(|size| size.table == table) {
                size.column = match size.column {
                    column if column == from => to,
                    column if from < column && column <= to => column - 1,
                    column if to <= column && column < from => column + 1,
                    column => column,
                };
            }
        }
        Some(move |cx: &mut App| edit(TableEdit { table, change }, cx))
    }

    /// Selects the row or column whose grip is at `position`.
    pub(crate) fn select_table_part_at(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(position) = self
            .table_position(position)
            .filter(|_| self.accepts_typing())
        else {
            return false;
        };
        let tables = self.shown_tables();
        let shown = tables.iter().find_map(|table| table.tool_at(position));
        let Some(shown) = shown.filter(|shown| {
            shown.is_under_pointer && matches!(shown.tool, Tool::Row(_) | Tool::Column(_))
        }) else {
            return false;
        };
        self.select_part(shown.table, shown.tool, cx);
        true
    }

    /// Selects the cells of the row or column that a grip belongs to.
    fn select_part(&mut self, table: usize, tool: Tool, cx: &mut Context<Self>) {
        let text = &self.display.text;
        let first = text.row_at(table);
        let Some(end) = self.display.table_row(first).map(|row| row.table.end) else {
            return;
        };
        let last = text.row_at(end);
        let cell = |row: usize, column: Option<usize>| {
            let row = self.display.table_row(row)?;
            let cell = column.map_or(row.cells.last(), |column| row.cells.get(column));
            cell.map(|cell| cell.text.clone())
        };
        let ends = match tool {
            Tool::Row(row) => cell(first + row, Some(0)).zip(cell(first + row, None)),
            Tool::Column(column) => {
                let last = (first..=last).rev().find_map(|row| cell(row, Some(column)));
                cell(first, Some(column)).zip(last)
            }
            _ => None,
        };
        if let Some((start, end)) = ends {
            self.set_selections(Selection::new(start.start, end.end), cx);
        }
    }

    /// Whether there was a drag to give up.
    pub(crate) fn cancel_table_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.table_tools.drag.take() else {
            return false;
        };
        self.table_tools.shown = None;
        if let Tool::Edge(column) = drag.shown.tool {
            self.set_column_width(drag.shown.table, column, drag.given_width, cx);
        }
        cx.notify();
        true
    }

    fn column_width(&self, table: usize, column: usize) -> Option<Pixels> {
        let mut sizes = self.display.column_sizes.iter();
        sizes
            .find(|size| size.table == table && size.column == column)
            .map(|size| size.width)
    }

    fn set_column_width(
        &mut self,
        table: usize,
        column: usize,
        width: Option<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let sizes = &mut self.display.column_sizes;
        sizes.retain(|size| size.table != table || size.column != column);
        sizes.extend(width.map(|width| ColumnSize {
            table,
            column,
            width: width.min(MAX_COLUMN_WIDTH),
        }));
        cx.notify();
    }

    /// Keeps the widths with their tables. A tool does not outlive a change of the text.
    pub(crate) fn follow_tables(&mut self, changes: &ChangeSet) {
        for size in &mut self.display.column_sizes {
            let is_typed = changes
                .edits()
                .iter()
                .any(|edit| edit.range == (size.table..size.table) && !edit.text.contains('\n'));
            let bias = if is_typed { Bias::Left } else { Bias::Right };
            size.table = changes.map_offset(size.table, bias);
        }
        self.table_tools.shown = None;
        self.table_tools.drag = None;
        self.table_tools.is_frame_old = true;
    }

    pub(crate) fn use_frame_for_tables(&mut self) {
        self.table_tools.is_frame_old = false;
    }

    pub(crate) fn paint_table_tools(&self, window: &mut Window) {
        let Some(frame) = &self.frame else {
            return;
        };
        let style = &self.display.style;
        let quiet = style.text.color.opacity(0.08);
        let strong = style.text.color.opacity(0.45);
        let drag = self.table_tools.drag.as_ref();
        let Some(shown) = drag
            .map(|drag| &drag.shown)
            .or(self.table_tools.shown.as_ref())
        else {
            return;
        };
        let area = shown.area + frame.origin;
        match shown.tool {
            Tool::Row(_) | Tool::Column(_) => {
                window.paint_quad(fill(area, quiet).corner_radii(px(4.)));
                paint_dots(area, matches!(shown.tool, Tool::Column(_)), strong, window);
            }
            Tool::AddRow | Tool::AddColumn => {
                window.paint_quad(fill(area, quiet).corner_radii(px(4.)));
                paint_plus(area.center(), strong, window);
            }
            Tool::Edge(column) => {
                let table = self.shown_table(shown.table);
                let edge = table.and_then(|table| table.columns.get(column).map(|x| x.end));
                let x = edge.unwrap_or_default() + frame.origin.x - px(1.);
                let line = Bounds::new(point(x, area.top()), size(px(2.), area.size.height));
                window.paint_quad(fill(line, strong));
            }
        }
        let line = drag.and_then(|drag| {
            let table = self.shown_table(shown.table)?;
            table.drop_line(shown.tool, drag.target?)
        });
        if let Some(line) = line {
            window.paint_quad(fill(line + frame.origin, style.caret));
        }
    }
}

fn paint_dots(area: Bounds<Pixels>, is_wide: bool, color: Hsla, window: &mut Window) {
    let dot = px(2.);
    for long in [-1., 0., 1.] {
        for short in [-0.5, 0.5] {
            let from_center = if is_wide {
                point(dot * 2. * long, dot * 2. * short)
            } else {
                point(dot * 2. * short, dot * 2. * long)
            };
            let corner = area.center() + from_center - point(dot / 2., dot / 2.);
            window.paint_quad(fill(Bounds::new(corner, size(dot, dot)), color).corner_radii(dot));
        }
    }
}

fn paint_plus(center: Point<Pixels>, color: Hsla, window: &mut Window) {
    let (length, thickness) = (px(9.), px(1.));
    for bar in [size(length, thickness), size(thickness, length)] {
        let corner = center - point(bar.width / 2., bar.height / 2.);
        window.paint_quad(fill(Bounds::new(corner, bar), color));
    }
}
