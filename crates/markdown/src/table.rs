use std::ops::Range;

use crate::{
    Alignment, Inline, Span, TableCell, TableRow,
    chars::is_blank,
    inline_parser::{self, Content, References, Segment},
};

pub(crate) fn parse_delimiter_row(text: &str) -> Option<Vec<Alignment>> {
    if !text
        .bytes()
        .all(|byte| matches!(byte, b'|' | b'-' | b':' | b' ' | b'\t'))
    {
        return None;
    }
    let text = text.trim();
    let text = text.strip_prefix('|').unwrap_or(text);
    let text = text.strip_suffix('|').unwrap_or(text);
    text.split('|')
        .map(|cell| {
            let cell = cell.trim();
            let left = cell.strip_prefix(':');
            let dashes = left.unwrap_or(cell);
            let right = dashes.strip_suffix(':');
            let dashes = right.unwrap_or(dashes);
            let is_marker = !dashes.is_empty() && dashes.bytes().all(|byte| byte == b'-');
            is_marker.then_some(match (left, right) {
                (None, None) => Alignment::None,
                (Some(_), None) => Alignment::Left,
                (None, Some(_)) => Alignment::Right,
                (Some(_), Some(_)) => Alignment::Center,
            })
        })
        .collect()
}

pub(crate) struct RowScan {
    range: Range<usize>,
    pipes: Vec<usize>,
    pub(crate) cells: Vec<Range<usize>>,
}

/// Splits a row at the pipes that are neither escaped nor inside a wikilink.
pub(crate) fn split_row(source: &str, range: Range<usize>) -> RowScan {
    let text = source[range.clone()].trim();
    let start = range.end - source[range].trim_start().len();
    let range = start..start + text.len();
    let bytes = &source.as_bytes()[..range.end];
    let mut pipes = Vec::new();
    let mut unlinked_until = start;
    let mut at = start;
    while at < range.end {
        match bytes[at] {
            b'\\' => at += 1,
            b'|' => pipes.push(at),
            b'[' if at >= unlinked_until && bytes.get(at + 1) == Some(&b'[') => {
                let close = memchr::memchr(b']', &bytes[at..]).map(|index| at + index);
                match close {
                    Some(close) if bytes.get(close + 1) == Some(&b']') => at = close + 1,
                    close => unlinked_until = close.unwrap_or(range.end),
                }
            }
            _ => {}
        }
        at += 1;
    }
    let mut cells = Vec::with_capacity(pipes.len() + 1);
    let mut cell_start = start;
    for pipe in &pipes {
        if *pipe > start {
            cells.push(cell_start..*pipe);
        }
        cell_start = pipe + 1;
    }
    if cell_start < range.end {
        cells.push(cell_start..range.end);
    }
    RowScan {
        range,
        pipes,
        cells,
    }
}

impl RowScan {
    pub(crate) fn parse(self, source: &str, base: usize, references: &mut References) -> TableRow {
        let span = |range: Range<usize>| Span::new(range.start - base, range.end - base);
        TableRow {
            span: span(self.range),
            pipes: self
                .pipes
                .into_iter()
                .map(|pipe| span(pipe..pipe + 1))
                .collect(),
            cells: self
                .cells
                .into_iter()
                .map(|cell| TableCell {
                    content: parse_cell(source, base, cell.clone(), references),
                    span: span(cell),
                })
                .collect(),
        }
    }
}

/// Parses a cell without the backslashes that escape its pipes.
fn parse_cell(
    source: &str,
    base: usize,
    cell: Range<usize>,
    references: &mut References,
) -> Vec<Inline> {
    let bytes = source.as_bytes();
    let mut start = cell.start;
    let mut end = cell.end;
    while start < end && is_blank(bytes[start]) {
        start += 1;
    }
    while end > start && is_blank(bytes[end - 1]) {
        end -= 1;
    }
    if start == end {
        return Vec::new();
    }
    let mut segments = Vec::with_capacity(1);
    let content_start = start;
    for index in memchr::memchr_iter(b'|', &bytes[content_start..end]) {
        let pipe = content_start + index;
        if pipe > start && bytes[pipe - 1] == b'\\' {
            segments.push(Segment {
                start,
                end: pipe - 1,
            });
            start = pipe;
        }
    }
    segments.push(Segment { start, end });
    inline_parser::parse(&Content::new(source, base, &segments), references)
}

/// The cells of a line of a table, without the pipes and with the blanks around their text.
pub fn split_table_row(line: &str) -> Vec<Range<usize>> {
    split_row(line, 0..line.len()).cells
}

/// Whether `text` between two pipes is one cell, and all of it.
pub fn is_table_cell(text: &str) -> bool {
    let line = format!("|{text}|");
    let cells = split_table_row(&line);
    cells.len() == 1 && cells[0] == (1..1 + text.len())
}
