use crate::change::{Bias, ChangeSet, EditError};
use ropey::{Rope, RopeSlice, iter::Bytes};
use std::{borrow::Cow, fmt, ops::Range};
use unicode_segmentation::{GraphemeCursor, GraphemeIncomplete, UnicodeSegmentation};

/// Identifies one state of a buffer. Versions of the same buffer are ordered by time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version(pub(crate) u64);

/// An immutable view of a buffer's text. Cloning is constant time, and a snapshot can be sent to
/// another thread.
///
/// Offsets are UTF-8 byte offsets. A line ends with `\n` or `\r\n`; the break is part of the text
/// but not of [`Snapshot::line_range`].
///
/// As with `str`, methods may panic when an offset is outside the text or inside a UTF-8 sequence.
/// [`Snapshot::clip_offset`] takes any offset and returns a valid one.
#[derive(Clone)]
pub struct Snapshot {
    rope: Rope,
    version: Version,
}

impl fmt::Debug for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Snapshot")
            .field("version", &self.version)
            .field("len", &self.len())
            .finish()
    }
}

impl fmt::Display for Snapshot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.rope.chunks().try_for_each(|chunk| f.write_str(chunk))
    }
}

impl Snapshot {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            rope: Rope::from_str(text),
            version: Version::default(),
        }
    }

    /// The text after a change that was made for this text. No buffer changes, so the version says
    /// nothing about the versions of a buffer.
    pub fn apply(&self, changes: &ChangeSet) -> Self {
        let mut rope = self.rope.clone();
        for edit in changes.edits().iter().rev() {
            let start = rope.byte_to_char(edit.range.start);
            let end = rope.byte_to_char(edit.range.end);
            if start < end {
                rope.remove(start..end);
            }
            if !edit.text.is_empty() {
                rope.insert(start, &edit.text);
            }
        }
        Self {
            rope,
            version: Version(self.version.0 + 1),
        }
    }

    pub fn version(&self) -> Version {
        self.version
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.rope.len_bytes()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[inline]
    pub fn line_count(&self) -> usize {
        self.rope.len_lines()
    }

    /// The row that contains `offset`.
    #[inline]
    pub fn row_at(&self, offset: usize) -> usize {
        self.rope.byte_to_line(offset)
    }

    /// The bytes of a line without its line break.
    #[inline]
    pub fn line_range(&self, row: usize) -> Range<usize> {
        let start = self.rope.line_to_byte(row);
        if row + 1 >= self.line_count() {
            return start..self.len();
        }
        let line_feed = self.rope.line_to_byte(row + 1) - 1;
        if line_feed > start && self.rope.byte(line_feed - 1) == b'\r' {
            start..line_feed - 1
        } else {
            start..line_feed
        }
    }

    /// The start of the line that contains `offset`.
    pub fn line_start_before(&self, offset: usize) -> usize {
        self.line_start(self.row_at(offset))
    }

    #[inline]
    pub fn line_start(&self, row: usize) -> usize {
        self.rope.line_to_byte(row)
    }

    /// The byte length of every line, line break included.
    pub fn line_lengths(&self, rows: Range<usize>) -> impl Iterator<Item = usize> + '_ {
        self.rope
            .lines_at(rows.start)
            .take(rows.len())
            .map(|line| line.len_bytes())
    }

    pub fn chunks(&self, range: Range<usize>) -> impl Iterator<Item = &str> {
        self.rope.byte_slice(range).chunks()
    }

    pub fn slice(&self, range: Range<usize>) -> Cow<'_, str> {
        self.rope.byte_slice(range).into()
    }

    pub fn rope_slice(&self, range: Range<usize>) -> RopeSlice<'_> {
        self.rope.byte_slice(range)
    }

    pub fn bytes_at(&self, offset: usize) -> Bytes<'_> {
        self.rope.bytes_at(offset)
    }

    pub fn is_char_boundary(&self, offset: usize) -> bool {
        if offset >= self.len() {
            return offset == self.len();
        }
        let (chunk, chunk_start, _, _) = self.rope.chunk_at_byte(offset);
        chunk.is_char_boundary(offset - chunk_start)
    }

    pub fn check_range(&self, range: &Range<usize>) -> Result<(), EditError> {
        if range.start > range.end || range.end > self.len() {
            return Err(EditError::OutOfBounds {
                range: range.clone(),
                len: self.len(),
            });
        }
        if !self.is_char_boundary(range.start) || !self.is_char_boundary(range.end) {
            return Err(EditError::NotCharBoundary(range.clone()));
        }
        Ok(())
    }

    pub fn offset_to_utf16(&self, offset: usize) -> usize {
        self.rope
            .char_to_utf16_cu(self.rope.byte_to_char(offset.min(self.len())))
    }

    pub fn offset_from_utf16(&self, offset: usize) -> usize {
        let offset = offset.min(self.rope.len_utf16_cu());
        self.rope.char_to_byte(self.rope.utf16_cu_to_char(offset))
    }

    pub fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    pub fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.offset_from_utf16(range.start);
        start..self.offset_from_utf16(range.end).max(start)
    }

    /// The nearest user-perceived character boundary at or beside `offset`.
    pub fn clip_offset(&self, offset: usize, bias: Bias) -> usize {
        let offset = offset.min(self.len());
        let mut boundary = offset;
        while !self.is_char_boundary(boundary) {
            boundary -= 1;
        }
        let start = if self.is_grapheme_boundary(boundary) {
            boundary
        } else {
            self.previous_grapheme(boundary)
        };
        match bias {
            Bias::Left => start,
            Bias::Right if start == offset => start,
            Bias::Right => self.next_grapheme(start),
        }
    }

    fn is_grapheme_boundary(&self, offset: usize) -> bool {
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        let (chunk, chunk_start, _, _) = self.rope.chunk_at_byte(offset);
        loop {
            match cursor.is_boundary(chunk, chunk_start) {
                Ok(boundary) => return boundary,
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let (context, context_start, _, _) = self.rope.chunk_at_byte(end - 1);
                    cursor.provide_context(&context[..end - context_start], context_start);
                }
                Err(_) => return true,
            }
        }
    }

    /// The end of the user-perceived character that starts at `offset`.
    pub fn next_grapheme(&self, offset: usize) -> usize {
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        let (mut chunk, mut chunk_start, _, _) = self.rope.chunk_at_byte(offset);
        loop {
            match cursor.next_boundary(chunk, chunk_start) {
                Ok(boundary) => return boundary.unwrap_or(self.len()),
                Err(GraphemeIncomplete::NextChunk) => {
                    let next = chunk_start + chunk.len();
                    (chunk, chunk_start, _, _) = self.rope.chunk_at_byte(next);
                }
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let (context, context_start, _, _) = self.rope.chunk_at_byte(end - 1);
                    cursor.provide_context(&context[..end - context_start], context_start);
                }
                Err(_) => return self.len(),
            }
        }
    }

    /// The start of the user-perceived character that ends at or contains the byte before `offset`.
    pub fn previous_grapheme(&self, offset: usize) -> usize {
        let mut cursor = GraphemeCursor::new(offset, self.len(), true);
        let (mut chunk, mut chunk_start, _, _) = self
            .rope
            .chunk_at_byte(offset.saturating_sub(1).min(self.len()));
        loop {
            match cursor.prev_boundary(chunk, chunk_start) {
                Ok(boundary) => return boundary.unwrap_or(0),
                Err(GraphemeIncomplete::PrevChunk) => {
                    (chunk, chunk_start, _, _) = self.rope.chunk_at_byte(chunk_start - 1);
                }
                Err(GraphemeIncomplete::PreContext(end)) => {
                    let (context, context_start, _, _) = self.rope.chunk_at_byte(end - 1);
                    cursor.provide_context(&context[..end - context_start], context_start);
                }
                Err(_) => return 0,
            }
        }
    }

    /// The end of the next word on or after `offset`. Stops at the end of a line, and crosses to the
    /// next line only from there.
    pub fn next_word_end(&self, offset: usize) -> usize {
        let mut row = self.row_at(offset);
        let mut from = offset;
        while row < self.line_count() {
            let line = self.line_range(row);
            if from <= line.end {
                let text = self.slice(from..line.end);
                let word = text
                    .split_word_bound_indices()
                    .find(|(_, segment)| is_word(segment));
                if let Some((start, word)) = word {
                    return from + start + word.len();
                }
                if from < line.end {
                    return line.end;
                }
            }
            row += 1;
            if row < self.line_count() {
                from = self.line_start(row);
            }
        }
        self.len()
    }

    /// The start of the word before `offset`. Stops at the start of a line, and crosses to the
    /// previous line only from there.
    pub fn previous_word_start(&self, offset: usize) -> usize {
        let mut row = self.row_at(offset);
        let mut to = offset;
        loop {
            let line = self.line_range(row);
            to = to.min(line.end);
            let text = self.slice(line.start..to);
            let word = text
                .split_word_bound_indices()
                .rev()
                .find(|(_, segment)| is_word(segment));
            if let Some((start, _)) = word {
                return line.start + start;
            }
            if to > line.start || row == 0 {
                return line.start;
            }
            row -= 1;
            to = self.line_range(row).end;
        }
    }

    /// The word, or the run of spaces or punctuation, around `offset`.
    pub fn word_around(&self, offset: usize) -> Range<usize> {
        let line = self.line_range(self.row_at(offset));
        let target = offset.min(line.end) - line.start;
        let text = self.slice(line.clone());
        let segment = text
            .split_word_bound_indices()
            .filter(|(start, segment)| (*start..=start + segment.len()).contains(&target))
            .max_by_key(|(start, segment)| (is_word(segment), *start));
        segment.map_or(offset..offset, |(start, segment)| {
            line.start + start..line.start + start + segment.len()
        })
    }
}

fn is_word(segment: &str) -> bool {
    segment
        .chars()
        .any(|character| character.is_alphanumeric() || character == '_')
}
