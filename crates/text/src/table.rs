use std::ops::Range;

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
