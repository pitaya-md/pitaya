//! Commands for the table that the caret is in. Lines that a command does not change stay as they
//! are, letter by letter.

use super::{Answer, Note, insert::insert_table, note::Edits};
use editor::{CellEdit, Selection, Selections, TableChange, TableEdit};
use markdown::{BlockKind, Document, is_table_cell, split_table_row};
use std::ops::Range;

const EMPTY_CELL: &str = "  ";
const EMPTY_DELIMITER: &str = " --- ";
/// What stands for a line break in a cell.
const LINE_BREAK: &str = "<br>";
const MIN_DASHES: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCommand {
    AddRowAbove,
    AddRowBelow,
    AddRowAtEnd,
    AddColumnLeft,
    AddColumnRight,
    AddColumnAtEnd,
    DuplicateRow,
    DuplicateColumn,
    MoveRowUp,
    MoveRowDown,
    MoveColumnLeft,
    MoveColumnRight,
    AlignLeft,
    AlignCenter,
    AlignRight,
    ClearCell,
    DeleteRow,
    DeleteColumn,
    Delete,
}

/// The table around a caret. Its header is line 0, the line with the dashes is line 1.
struct Table {
    start: usize,
    /// Where each line is, without what the containers around the table put before it.
    lines: Vec<Range<usize>>,
    texts: Vec<String>,
    /// What a new line starts with.
    prefix: String,
    line: usize,
    column: usize,
}

const DELIMITER: usize = 1;

fn cells(line: &str) -> Vec<String> {
    let cells = split_table_row(line).into_iter();
    cells.map(|cell| line[cell].to_owned()).collect()
}

fn write(cells: &[String]) -> String {
    let cells = cells.iter().map(|cell| {
        // The end of the line protected this backslash from the pipe.
        let escapes_pipe = cell.ends_with('\\') && !is_table_cell(cell);
        format!("{cell}{}|", if escapes_pipe { " " } else { "" })
    });
    format!("|{}", cells.collect::<String>())
}

fn filler(line: usize) -> String {
    let text = if line == DELIMITER {
        EMPTY_DELIMITER
    } else {
        EMPTY_CELL
    };
    text.to_owned()
}

fn pad(cells: &mut Vec<String>, line: usize, len: usize) {
    while cells.len() < len {
        cells.push(filler(line));
    }
}

/// Where a caret goes in a cell: to the start of its text.
fn text_start(source: &str, cell: Range<usize>) -> usize {
    let text = &source[cell.clone()];
    let blanks = text.len() - text.trim_start_matches([' ', '\t']).len();
    let is_empty = blanks == text.len();
    cell.start + if is_empty { blanks.min(1) } else { blanks }
}

impl Table {
    fn at(note: &Note, offset: usize) -> Option<Self> {
        let place = note.place(offset);
        let (section, block) = place.leaf?;
        let BlockKind::Table(table) = &block.kind else {
            return None;
        };
        let rows = std::iter::once(table.header.span)
            .chain([table.delimiter])
            .chain(table.rows.iter().map(|row| row.span));
        let source = note.source();
        let lines: Vec<_> = rows
            .map(|span| {
                let range = section.resolve(span);
                let text = &source[range.clone()];
                range.end - text.trim_start().len()..range.start + text.trim_end().len()
            })
            .collect();
        let caret_line = note.line(offset);
        let line = lines
            .iter()
            .position(|line| caret_line.start <= line.start && line.end <= caret_line.end)?;
        let texts: Vec<_> = lines
            .iter()
            .map(|line| source[line.clone()].to_owned())
            .collect();
        let within = offset.saturating_sub(lines[line].start);
        let cells = split_table_row(&texts[line]);
        let column = cells.iter().take_while(|cell| cell.end < within).count();
        let mut table = Self {
            start: section.resolve(block.span).start,
            prefix: note.content_prefix(&place.levels),
            line,
            column,
            lines,
            texts,
        };
        let is_closed = cells
            .last()
            .is_none_or(|cell| cell.end < table.texts[line].len());
        let last = if is_closed {
            table.columns()
        } else {
            cells.len()
        };
        table.column = column.min(last.saturating_sub(1));
        Some(table)
    }

    fn width(&self, line: usize) -> usize {
        split_table_row(&self.texts[line]).len()
    }

    /// How many columns show, which are more than the header has when a row has more cells.
    fn columns(&self) -> usize {
        let widths = (0..self.texts.len()).map(|line| self.width(line));
        widths.max().unwrap_or_default()
    }

    fn last_row(&self) -> Option<usize> {
        (0..self.texts.len()).rfind(|line| *line != DELIMITER)
    }

    fn change(&mut self, line: usize, change: impl FnOnce(&mut Vec<String>)) {
        let before = cells(&self.texts[line]);
        let mut after = before.clone();
        change(&mut after);
        if after != before {
            self.texts[line] = write(&after);
        }
    }

    fn change_all(&mut self, mut change: impl FnMut(usize, &mut Vec<String>)) {
        for line in 0..self.texts.len() {
            self.change(line, |cells| change(line, cells));
        }
    }

    fn insert_line(&mut self, line: usize, text: String) {
        self.texts.insert(line, text);
        self.line = line;
    }

    fn empty_line(&self) -> String {
        write(&vec![EMPTY_CELL.to_owned(); self.width(0)])
    }

    fn insert_column(&mut self, at: usize) {
        self.change_all(|line, cells| {
            if line <= DELIMITER {
                pad(cells, line, at);
            }
            if at <= cells.len() {
                cells.insert(at, filler(line));
            }
        });
        self.column = at;
    }

    fn move_column(&mut self, to: usize) {
        let from = self.column;
        self.change_all(|line, cells| {
            if line <= DELIMITER || cells.len() > from.min(to) {
                pad(cells, line, from.max(to) + 1);
                let cell = cells.remove(from);
                cells.insert(to, cell);
            }
        });
        self.column = to;
    }

    fn align(&mut self, starts: bool, ends: bool) {
        let column = self.column;
        for line in 0..=DELIMITER {
            self.change(line, |cells| pad(cells, line, column + 1));
        }
        self.change(DELIMITER, |cells| {
            let cell = &cells[column];
            let marker = cell.trim();
            let colons = usize::from(starts) + usize::from(ends);
            let dashes = marker.len().saturating_sub(colons).max(MIN_DASHES);
            let aligned = format!(
                "{}{}{}",
                if starts { ":" } else { "" },
                "-".repeat(dashes),
                if ends { ":" } else { "" }
            );
            cells[column] = cell.replacen(marker, &aligned, 1);
        });
    }

    /// Whether the command can be done. The table is as it was when it cannot.
    fn run(&mut self, command: TableCommand) -> bool {
        use TableCommand as Do;
        let (line, column) = (self.line, self.column);
        let last = self.texts.len() - 1;
        match command {
            Do::AddRowAbove if line <= DELIMITER => {
                let empty = self.empty_line();
                let header = std::mem::replace(&mut self.texts[0], empty);
                self.insert_line(DELIMITER + 1, header);
                self.line = 0;
            }
            Do::AddRowAbove => self.insert_line(line, self.empty_line()),
            Do::AddRowBelow => self.insert_line(line.max(DELIMITER) + 1, self.empty_line()),
            Do::AddRowAtEnd => self.insert_line(last + 1, self.empty_line()),
            Do::AddColumnLeft => self.insert_column(column),
            Do::AddColumnRight => self.insert_column(column + 1),
            Do::AddColumnAtEnd => self.insert_column(self.columns()),
            Do::DuplicateRow => {
                let copied = if line == DELIMITER { 0 } else { line };
                self.insert_line(line.max(DELIMITER) + 1, self.texts[copied].clone());
            }
            Do::DuplicateColumn => {
                self.change_all(|line, cells| {
                    if line <= DELIMITER {
                        pad(cells, line, column + 1);
                    }
                    if let Some(cell) = cells.get(column).cloned() {
                        cells.insert(column, cell);
                    }
                });
                self.column = column + 1;
            }
            Do::MoveRowUp if line > DELIMITER + 1 => {
                self.texts.swap(line, line - 1);
                self.line = line - 1;
            }
            Do::MoveRowDown if line > DELIMITER && line < last => {
                self.texts.swap(line, line + 1);
                self.line = line + 1;
            }
            Do::MoveColumnLeft if column > 0 => self.move_column(column - 1),
            Do::MoveColumnRight if column + 1 < self.columns() => self.move_column(column + 1),
            Do::AlignLeft => self.align(false, false),
            Do::AlignCenter => self.align(true, true),
            Do::AlignRight => self.align(false, true),
            Do::ClearCell if line != DELIMITER => {
                self.change(line, |cells| {
                    if let Some(cell) = cells.get_mut(column).filter(|cell| !cell.trim().is_empty())
                    {
                        *cell = EMPTY_CELL.to_owned();
                    }
                });
            }
            Do::DeleteRow if line > DELIMITER => {
                self.texts.remove(line);
                let is_last = line > self.texts.len() - 1;
                self.line = match line - usize::from(is_last) {
                    DELIMITER => 0,
                    line => line,
                };
            }
            Do::DeleteRow if line == 0 && last > DELIMITER => {
                self.texts[0] = self.texts.remove(DELIMITER + 1);
                self.square_header();
            }
            Do::DeleteColumn if self.columns() > 1 => {
                self.change_all(|_, cells| {
                    if column < cells.len() {
                        cells.remove(column);
                    }
                    if cells.is_empty() {
                        cells.push(EMPTY_CELL.to_owned());
                    }
                });
                self.square_header();
                self.column = column.min(self.columns() - 1);
            }
            _ => return false,
        }
        true
    }

    /// Clears and deletes everything in `block`. Other commands are about the cell with the caret.
    fn run_on(&mut self, command: TableCommand, block: Option<Block>) -> bool {
        let Some(block) = block else {
            return self.run(command);
        };
        let lines = block.lines().collect::<Vec<_>>();
        match command {
            TableCommand::ClearCell => {
                for line in lines {
                    for column in block.columns.clone() {
                        (self.line, self.column) = (line, column);
                        self.run(command);
                    }
                }
                true
            }
            TableCommand::DeleteRow => lines.into_iter().rev().fold(false, |changed, line| {
                self.line = line;
                self.run(command) || changed
            }),
            TableCommand::DeleteColumn => block.columns.rev().fold(false, |changed, column| {
                self.column = column;
                self.run(command) || changed
            }),
            _ => self.run(command),
        }
    }

    /// The header has as many cells as the line below it, or there is no table.
    fn square_header(&mut self) {
        let width = self.width(0).max(self.width(DELIMITER));
        for line in 0..=DELIMITER {
            self.change(line, |cells| pad(cells, line, width));
        }
    }

    /// The changes that turn the lines of the note into the new ones.
    fn edits(&self, note: &Note) -> Edits {
        let old: Vec<_> = self
            .lines
            .iter()
            .map(|line| &note.source()[line.clone()])
            .collect();
        let new = &self.texts;
        let shorter = old.len().min(new.len());
        let same = |pairs: &mut dyn Iterator<Item = (&&str, &String)>| {
            pairs.take_while(|(old, new)| **old == new.as_str()).count()
        };
        let before = same(&mut old.iter().zip(new));
        let after = same(&mut old.iter().rev().zip(new.iter().rev())).min(shorter - before.max(1));
        let old = before..old.len() - after;
        let new = &new[before..new.len() - after];
        let mut edits = Edits::new();
        for (line, text) in self.lines[old.clone()].iter().zip(new) {
            note.replace(line.clone(), text, &mut edits);
        }
        let shared = old.len().min(new.len());
        let line_end = |line: usize| note.line(self.lines[line].start).end;
        if old.len() > shared {
            let from = line_end(old.start + shared - 1);
            edits.push((from..line_end(old.end - 1), String::new()));
        } else if new.len() > shared {
            let at = line_end(old.start + shared - 1);
            let added = new[shared..].iter();
            let added = added.map(|line| format!("{}{}{line}", note.line_break(), self.prefix));
            edits.push((at..at, added.collect()));
        }
        edits
    }

    fn finish(self, mut note: Note) -> Answer {
        let edits = self.edits(&note);
        note.edit(edits)?;
        let caret = note.cell_text_start(self.start, self.line, self.column);
        note.finish(Selection::caret(caret.unwrap_or(self.start)).into())
    }
}

impl Note {
    fn cell_text_start(&self, table: usize, line: usize, column: usize) -> Option<usize> {
        let table = Table::at(self, table)?;
        let cells = split_table_row(&table.texts[line]);
        let cell = cells.get(column).or(cells.last())?;
        let start = table.lines[line].start;
        let cell = start + cell.start..start + cell.end;
        Some(text_start(self.source(), cell))
    }
}

/// Runs a command on the table that the caret is in. There is no answer outside of tables.
pub fn change_table(mut note: Note, selections: &Selections, command: TableCommand) -> Answer {
    let Some(mut table) = Table::at(&note, selections.primary().head) else {
        return Ok(None);
    };
    if command == TableCommand::Delete {
        let end = table.lines.last().map_or(table.start, |line| line.end);
        note.edit(vec![(table.start..end, String::new())])?;
        return note.finish(Selection::caret(table.start).into());
    }
    let block = Table::with_block(&note, selections.primary()).map(|(_, block)| block);
    if table.run_on(command, block.filter(|block| !block.is_one_cell())) {
        table.finish(note)
    } else {
        note.finish(selections.clone())
    }
}

/// Deletes the rows or the columns that are selected from one end to the other, or the table when
/// that is all of it. There is no answer for other cells.
pub fn delete_selected_parts(note: Note, selections: &Selections) -> Answer {
    if selections.len() > 1 {
        return Ok(None);
    }
    let Some((table, block)) = Table::with_block(&note, selections.primary()) else {
        return Ok(None);
    };
    if block.is_one_cell() {
        return Ok(None);
    }
    let has_all_rows = block.lines.start == 0 && block.lines().last() == table.last_row();
    let has_all_columns = block.columns.len() == table.columns();
    let command = match (has_all_rows, has_all_columns) {
        (true, true) => TableCommand::Delete,
        (false, true) => TableCommand::DeleteRow,
        (true, false) => TableCommand::DeleteColumn,
        (false, false) => return Ok(None),
    };
    change_table(note, selections, command)
}

/// Makes a change that the pointer asked for.
pub fn edit_table(note: Note, selections: &Selections, edit: TableEdit) -> Answer {
    let Some(mut table) = Table::at(&note, edit.table) else {
        return note.finish(selections.clone());
    };
    let is_done = match edit.change {
        TableChange::AddRow => table.run(TableCommand::AddRowAtEnd),
        TableChange::AddColumn => table.run(TableCommand::AddColumnAtEnd),
        TableChange::MoveRow { from, to } => {
            let body = DELIMITER + 1..table.texts.len();
            let is_body = body.contains(&from) && body.contains(&to);
            if is_body {
                let row = table.texts.remove(from);
                table.insert_line(to, row);
            }
            is_body
        }
        TableChange::MoveColumn { from, to } => {
            let columns = 0..table.columns();
            let is_inside = columns.contains(&from) && columns.contains(&to);
            if is_inside {
                table.column = from;
                table.move_column(to);
            }
            is_inside
        }
    };
    if is_done {
        table.finish(note)
    } else {
        note.finish(selections.clone())
    }
}

/// Goes to a cell, which is added when the row does not have it or when there is no such row.
fn go_to(mut table: Table, note: Note, line: usize, column: usize) -> Answer {
    if line >= table.texts.len() {
        table.insert_line(line, table.empty_line());
    }
    table.line = line;
    table.column = column;
    table.change(line, |cells| pad(cells, line, column + 1));
    table.finish(note)
}

fn below(line: usize) -> usize {
    line.max(DELIMITER) + 1
}

/// Goes to the cell after the one with the caret. After the last one a new row starts.
pub fn next_cell(note: Note, selections: &Selections) -> Answer {
    let Some(table) = Table::at(&note, selections.primary().head) else {
        return Ok(None);
    };
    if table.line == DELIMITER {
        return Ok(None);
    }
    let width = table.width(0).max(table.width(table.line));
    let (line, column) = if table.column + 1 < width {
        (table.line, table.column + 1)
    } else {
        (below(table.line), 0)
    };
    go_to(table, note, line, column)
}

pub fn previous_cell(note: Note, selections: &Selections) -> Answer {
    let Some(table) = Table::at(&note, selections.primary().head) else {
        return Ok(None);
    };
    let (line, column) = match (table.line, table.column) {
        (line, column) if column > 0 => (line, column - 1),
        (0, _) => return note.finish(selections.clone()),
        (line, _) => {
            let line = if line <= DELIMITER + 1 { 0 } else { line - 1 };
            (line, table.width(0).max(table.width(line)) - 1)
        }
    };
    go_to(table, note, line, column)
}

/// Goes to the cell below the one with the caret. Below the last row a new one starts.
pub fn next_row(note: Note, selections: &Selections) -> Answer {
    let Some(table) = Table::at(&note, selections.primary().head) else {
        return Ok(None);
    };
    let column = if table.line == DELIMITER {
        0
    } else {
        table.column
    };
    let line = below(table.line);
    go_to(table, note, line, column)
}

/// Breaks the line in a cell, which cannot hold a line break of the text.
pub fn break_line_in_cell(mut note: Note, selections: &Selections) -> Answer {
    let is_in_cells = selections.iter().all(|selection| {
        Table::at(&note, selection.head).is_some_and(|table| table.line != DELIMITER)
    });
    if !is_in_cells {
        return Ok(None);
    }
    let carets = note.delete_selected(selections)?;
    let edits = carets
        .iter()
        .map(|caret| (caret.range(), LINE_BREAK.to_owned()));
    let changes = note.edit(edits.collect())?;
    note.finish(
        carets.transform(|caret| {
            Selection::caret(changes.map_offset(caret.head, editor::Bias::Right))
        }),
    )
}

/// The cells that a selection reaches over, or the one with the caret.
struct Block {
    lines: Range<usize>,
    columns: Range<usize>,
}

impl Block {
    fn lines(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines.clone().filter(|line| *line != DELIMITER)
    }

    fn is_one_cell(&self) -> bool {
        self.lines.len() == 1 && self.columns.len() == 1
    }
}

impl Table {
    /// The table at `selection`, with the block that starts at one of its ends and stops at the
    /// other.
    fn with_block(note: &Note, selection: Selection) -> Option<(Self, Block)> {
        let table = Self::at(note, selection.head)?;
        let other = Self::at(note, selection.anchor).filter(|other| other.start == table.start)?;
        let lines = table.line.min(other.line)..table.line.max(other.line) + 1;
        let last = lines.end - 1;
        // The start of a line before its pipe is the end of the row above.
        let is_row_end = lines.len() > 1
            && table.texts[last].starts_with('|')
            && selection.range().end <= table.lines[last].start;
        let block = Block {
            lines: lines.start..lines.end - usize::from(is_row_end),
            columns: table.column.min(other.column)..table.column.max(other.column) + 1,
        };
        Some((table, block))
    }

    fn cell_text(&self, line: usize, column: usize) -> String {
        let cell = cells(&self.texts[line]).into_iter().nth(column);
        let text = cell.unwrap_or_default();
        text.trim().replace("\\|", "|").replace('\t', " ")
    }

    fn tab_separated(&self, block: &Block) -> String {
        let rows = block.lines().map(|line| {
            let cells = block.columns.clone();
            let cells = cells.map(|column| self.cell_text(line, column));
            cells.collect::<Vec<_>>().join("\t")
        });
        rows.collect::<Vec<_>>().join("\n")
    }

    /// Writes rows of cells over the ones from `block` on. The table grows when they do not fit.
    fn write_rows(&mut self, rows: &[Vec<String>], block: &Block) {
        let width = rows.iter().map(Vec::len).max().unwrap_or_default();
        let columns = block.columns.start + width;
        for line in 0..=DELIMITER {
            self.change(line, |cells| pad(cells, line, columns));
        }
        let mut line = block.lines.start;
        for row in rows {
            if line == self.texts.len() {
                self.insert_line(line, self.empty_line());
            }
            self.change(line, |cells| {
                pad(cells, line, block.columns.start + row.len());
                for (cell, text) in cells[block.columns.start..].iter_mut().zip(row) {
                    if cell.trim() != text {
                        *cell = format!(" {text} ");
                    }
                }
            });
            self.line = line;
            line = if line == 0 { DELIMITER + 1 } else { line + 1 };
        }
        self.column = block.columns.start + rows.last().map_or(1, Vec::len).max(1) - 1;
    }
}

/// What of a table a copy takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableCopy {
    Markdown,
    Cells,
    Row,
    Column,
}

/// The table that the caret is in, or a part of it, as text for the clipboard. Tabs separate the
/// cells unless it is Markdown.
pub fn copy_table(note: &Note, selections: &Selections, copy: TableCopy) -> Option<String> {
    let table = Table::at(note, selections.primary().head)?;
    if copy == TableCopy::Markdown {
        return Some(table.texts.join("\n"));
    }
    let mut block = Block {
        lines: 0..table.texts.len(),
        columns: 0..table.columns(),
    };
    if copy == TableCopy::Row {
        block.lines = table.line..table.line + 1;
    } else if copy == TableCopy::Column {
        block.columns = table.column..table.column + 1;
    }
    Some(table.tab_separated(&block))
}

/// The text of the cells that the selection reaches over, when it is more than one.
pub fn copy_cells(note: &Note, selections: &Selections) -> Option<String> {
    if selections.len() > 1 {
        return None;
    }
    let (table, block) = Table::with_block(note, selections.primary())?;
    (!block.is_one_cell()).then(|| table.tab_separated(&block))
}

/// Pastes the rows of a spreadsheet or of another table over the cells from the caret on. Outside
/// of tables, rows with tabs become a new table. Plain text goes into every selected cell.
pub fn paste_cells(mut note: Note, selections: &Selections, pasted: &str) -> Answer {
    if selections.len() > 1 {
        return Ok(None);
    }
    let selection = selections.primary();
    let Some((mut table, mut block)) = Table::with_block(&note, selection) else {
        return if Table::at(&note, selection.head).is_none() {
            paste_new_table(note, selection, pasted)
        } else {
            Ok(None)
        };
    };
    if block.lines.start == DELIMITER {
        block.lines.start += 1;
    }
    if block.lines.is_empty() {
        return Ok(None);
    }
    match parse_rows(pasted) {
        Some(rows) => table.write_rows(&rows, &block),
        None if block.is_one_cell() => return Ok(None),
        None => {
            let row = vec![to_cell(pasted); block.columns.len()];
            table.write_rows(&vec![row; block.lines().count()], &block);
        }
    }
    let edits = table.edits(&note);
    note.edit(edits)?;
    let caret = note.cell_text_start(table.start, table.line, table.column);
    note.finish(Selection::caret(caret.unwrap_or(table.start)).into())
}

fn paste_new_table(mut note: Note, selection: Selection, pasted: &str) -> Answer {
    let line = note.line(selection.head);
    let place = note.place(selection.head);
    let can_start = selection.is_caret() && !place.is_verbatim() && note.is_blank(&line);
    let rows = parse_rows(pasted).filter(|rows| can_start && is_from_spreadsheet(rows));
    let Some(rows) = rows else {
        return Ok(None);
    };
    // A line belongs to the list item above it only once it has text.
    let start = selection.head;
    note.edit(vec![(start..start, "x".to_owned())])?;
    insert_table(note, &Selection::new(start, start + 1).into(), &rows)
}

/// Whether rows with tabs are a table, and not a list of a word processor or indented text.
fn is_from_spreadsheet(rows: &[Vec<String>]) -> bool {
    let width = rows.first().map_or(0, Vec::len);
    let is_even = rows.iter().all(|row| row.len() == width);
    let is_list = rows.iter().all(|row| {
        let marker = row[0].trim_start_matches('(').trim_end_matches(['.', ')']);
        let is_numbered = marker.len() < row[0].len()
            && marker.len() <= 5
            && marker.chars().all(char::is_alphanumeric);
        let is_bullet = row[0].chars().count() == 1 && !row[0].starts_with(char::is_alphanumeric);
        is_numbered || is_bullet || row[0].is_empty()
    });
    rows.len() > 1 && width > 1 && is_even && !is_list
}

/// The cells of text from a spreadsheet, or of a table in Markdown.
fn parse_rows(text: &str) -> Option<Vec<Vec<String>>> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_end_matches('\n');
    if let Some(rows) = parse_markdown_rows(text) {
        return Some(rows);
    }
    text.contains('\t').then(|| parse_tab_separated(text))
}

fn parse_markdown_rows(text: &str) -> Option<Vec<Vec<String>>> {
    let document = Document::parse(text).ok()?;
    let mut blocks = document
        .sections()
        .flat_map(|section| section.blocks().iter().map(move |block| (section, block)));
    let (Some((section, block)), None) = (blocks.next(), blocks.next()) else {
        return None;
    };
    let BlockKind::Table(table) = &block.kind else {
        return None;
    };
    let rows = std::iter::once(&table.header).chain(&table.rows);
    let rows = rows.map(|row| {
        let cells = row.cells.iter();
        let cells = cells.map(|cell| text[section.resolve(cell.span)].trim().to_owned());
        cells.collect()
    });
    Some(rows.collect())
}

/// A spreadsheet puts a cell with line breaks or tabs in quotes, and doubles the quotes in it.
fn parse_tab_separated(text: &str) -> Vec<Vec<String>> {
    let mut rows = vec![Vec::new()];
    let mut rest = text;
    loop {
        let (cell, after) = quoted_cell(rest).unwrap_or_else(|| {
            let end = rest.find(['\t', '\n']).unwrap_or(rest.len());
            (rest[..end].to_owned(), &rest[end..])
        });
        if let Some(row) = rows.last_mut() {
            row.push(to_cell(&cell));
        }
        let mut after = after.chars();
        match after.next() {
            Some('\n') => rows.push(Vec::new()),
            Some(_) => {}
            None => return rows,
        }
        rest = after.as_str();
    }
}

fn quoted_cell(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('"')?;
    let mut cell = String::new();
    loop {
        let (before, after) = rest.split_once('"')?;
        cell.push_str(before);
        match after.strip_prefix('"') {
            Some(after) => {
                cell.push('"');
                rest = after;
            }
            None => {
                let ends = after.is_empty() || after.starts_with(['\t', '\n']);
                let is_needed = cell.contains(['\t', '\n', '"']);
                return (ends && is_needed).then_some((cell, after));
            }
        }
    }
}

/// Text as it stands in a cell.
pub(super) fn to_cell(text: &str) -> String {
    let text = text
        .trim()
        .replace("\r\n", "\n")
        .replace(['\r', '\n'], LINE_BREAK);
    let text = text.replace('\t', " ");
    if is_table_cell(&format!(" {text} ")) {
        text
    } else {
        escape_pipes(&text)
    }
}

/// Changes an edit in a cell so that the row keeps its cells: pipes are escaped and go with their
/// backslash, and no backslash ends up in front of the pipe that closes the cell. At the end of a
/// row that has no closing pipe yet, a typed pipe is that one.
pub(crate) fn fit_cell(edit: &CellEdit) -> Option<(Range<usize>, String)> {
    let is_opened = edit.line[..edit.cell.start].ends_with('|');
    let is_closed = edit.line[edit.cell.end..].starts_with('|');
    if edit.text == "|" && !is_closed && edit.range == (edit.cell.end..edit.cell.end) {
        return Some((edit.range.clone(), edit.text.to_owned()));
    }
    let range = with_whole_pipes(edit.line, edit.range.clone());
    let before = &edit.line[edit.cell.start..range.start];
    let after = &edit.line[range.end..edit.cell.end];
    let is_emptied = [before, edit.text, after]
        .iter()
        .all(|text| text.trim().is_empty())
        && !edit.line[edit.cell.clone()].trim().is_empty();
    if is_emptied && !(is_opened && is_closed) {
        let start = if is_opened { "" } else { "|" };
        let end = if is_closed { "" } else { "|" };
        return Some((edit.cell.clone(), format!("{start}{EMPTY_CELL}{end}")));
    }
    let escaped = escape_pipes(edit.text);
    let texts = [
        edit.text.to_owned(),
        escaped.clone(),
        edit.text.to_owned() + " ",
        escaped + " ",
    ];
    let text = texts
        .into_iter()
        .find(|text| is_table_cell(&format!("{before}{text}{after}")));
    text.map(|text| (range, text))
}

/// Takes in the other half of an escaped pipe that `range` replaces a part of.
fn with_whole_pipes(cell: &str, range: Range<usize>) -> Range<usize> {
    if range.is_empty() {
        return range;
    }
    let splits_pipe =
        |offset: usize| cell[..offset].ends_with('\\') && cell[offset..].starts_with('|');
    let start = range.start - usize::from(splits_pipe(range.start));
    start..range.end + usize::from(splits_pipe(range.end))
}

fn escape_pipes(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 1);
    let mut is_escaped = false;
    for character in text.chars() {
        if character == '|' && !is_escaped {
            escaped.push('\\');
        }
        is_escaped = character == '\\' && !is_escaped;
        escaped.push(character);
    }
    escaped
}
