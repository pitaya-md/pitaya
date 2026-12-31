use crate::{Line, Span, chars::is_blank};

const TAB_STOP: usize = 4;

/// A position in one line that counts columns, so that a tab can be consumed in part.
#[derive(Clone, Copy)]
pub(crate) struct Cursor<'a> {
    source: &'a str,
    pub(crate) position: usize,
    column: usize,
    /// Columns already consumed of the tab at `position`.
    tab_used: usize,
    /// The end of the line, without its line ending.
    pub(crate) end: usize,
}

#[derive(Clone, Copy)]
pub(crate) struct Indent {
    pub(crate) columns: usize,
    /// The first byte that is not blank, or the end of the line.
    pub(crate) position: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(source: &'a str, line: &LineBounds) -> Self {
        Self {
            source,
            position: line.start,
            column: 0,
            tab_used: 0,
            end: line.end,
        }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        (at < self.end).then(|| self.source.as_bytes()[at])
    }

    fn tab_width(&self) -> usize {
        TAB_STOP - self.column % TAB_STOP
    }

    pub(crate) fn indent(&self) -> Indent {
        let mut cursor = *self;
        while let Some(byte) = cursor.byte(cursor.position).filter(|byte| is_blank(*byte)) {
            cursor.column += if byte == b'\t' { cursor.tab_width() } else { 1 };
            cursor.position += 1;
        }
        Indent {
            columns: cursor.column - self.column,
            position: cursor.position,
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.indent().position == self.end
    }

    pub(crate) fn skip_indent(&mut self) {
        let indent = self.indent();
        self.column += indent.columns;
        self.position = indent.position;
        self.tab_used = 0;
    }

    /// Consumes up to `columns` columns of blanks.
    pub(crate) fn skip_columns(&mut self, columns: usize) {
        let mut left = columns;
        while left > 0 {
            let width = match self.byte(self.position) {
                Some(b'\t') => self.tab_width(),
                Some(b' ') => 1,
                _ => return,
            };
            let used = width.min(left);
            self.column += used;
            left -= used;
            if used == width {
                self.position += 1;
                self.tab_used = 0;
            } else {
                self.tab_used += used;
            }
        }
    }

    /// Moves past `len` bytes that are not blank and each take one column.
    pub(crate) fn skip_marker(&mut self, len: usize) {
        self.position += len;
        self.column += len;
    }

    pub(crate) fn text(&self) -> &'a str {
        &self.source[self.position..self.end]
    }

    /// The rest of the line as verbatim content.
    pub(crate) fn line(&self, base: usize) -> Line {
        let (padding, start) = if self.tab_used > 0 {
            (self.tab_width(), self.position + 1)
        } else {
            (0, self.position)
        };
        Line {
            padding: padding as u8,
            span: Span::new(start - base, self.end - base),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LineBounds {
    pub(crate) start: usize,
    /// The end of the text, without the line ending.
    pub(crate) end: usize,
    /// The start of the next line.
    pub(crate) next: usize,
}

impl LineBounds {
    pub(crate) fn at(source: &str, start: usize) -> Self {
        let rest = &source.as_bytes()[start..];
        let (end, next) = match memchr::memchr(b'\n', rest) {
            Some(index) => (start + index, start + index + 1),
            None => (source.len(), source.len()),
        };
        let end = if end > start && next > end && source.as_bytes()[end - 1] == b'\r' {
            end - 1
        } else {
            end
        };
        Self { start, end, next }
    }

    pub(crate) fn text<'a>(&self, source: &'a str) -> &'a str {
        &source[self.start..self.end]
    }
}
