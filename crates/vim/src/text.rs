//! Motions and text objects, on the text alone.

use editor::{Bias, Snapshot};
use std::ops::Range;

use crate::command::{Extent, FindChar, Motion, Object, ObjectKind};

/// The text that the editor shows, which can start after something that is shown elsewhere.
#[derive(Clone, Copy)]
pub(crate) struct Text<'a> {
    pub snapshot: &'a Snapshot,
    pub start: usize,
}

/// A range that an operator works on. A range of whole lines leaves out the last line's break.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub range: Range<usize>,
    pub is_lines: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Class {
    Blank,
    Word,
    Punctuation,
}

impl Text<'_> {
    pub fn end(&self) -> usize {
        self.snapshot.len()
    }

    pub fn row(&self, offset: usize) -> usize {
        self.snapshot.row_at(offset)
    }

    pub fn first_row(&self) -> usize {
        self.row(self.start)
    }

    pub fn last_row(&self) -> usize {
        self.snapshot.line_count() - 1
    }

    pub fn line(&self, row: usize) -> Range<usize> {
        let row = row.clamp(self.first_row(), self.last_row());
        self.snapshot.line_range(row)
    }

    pub fn line_around(&self, offset: usize) -> Range<usize> {
        self.line(self.row(offset))
    }

    pub fn next(&self, offset: usize) -> usize {
        self.snapshot.next_grapheme(offset)
    }

    pub fn previous(&self, offset: usize) -> usize {
        self.snapshot.previous_grapheme(offset).max(self.start)
    }

    /// The end of the character at an offset. A line break counts only by itself.
    pub fn after(&self, offset: usize) -> usize {
        let line = self.line_around(offset);
        if offset < line.end {
            self.next(offset).min(line.end)
        } else {
            offset
        }
    }

    /// The first scalar of the character at an offset.
    pub fn character(&self, offset: usize) -> Option<char> {
        if offset >= self.end() {
            return None;
        }
        self.snapshot
            .slice(offset..self.next(offset))
            .chars()
            .next()
    }

    /// Where the caret is when it is on a character and not between two.
    pub fn on_character(&self, offset: usize) -> usize {
        let line = self.line_around(offset);
        if offset >= line.end && !line.is_empty() {
            self.previous(line.end)
        } else {
            offset.max(line.start)
        }
    }

    pub fn column(&self, offset: usize) -> usize {
        let start = self.line_around(offset).start;
        let mut at = start;
        let mut column = 0;
        while at < offset {
            at = self.next(at);
            column += 1;
        }
        column
    }

    /// The offset of a column, or the end of a line that is shorter.
    pub fn at_column(&self, row: usize, column: usize) -> usize {
        let line = self.line(row);
        if column >= line.len() {
            return line.end;
        }
        let mut at = line.start;
        for _ in 0..column {
            if at >= line.end {
                break;
            }
            at = self.next(at);
        }
        at.min(line.end)
    }

    pub fn first_nonblank(&self, row: usize) -> usize {
        let line = self.line(row);
        let text = self.snapshot.slice(line.clone());
        let indent = text.len() - text.trim_start().len();
        self.on_character(line.start + indent)
    }

    /// The spaces and tabs that a line starts with.
    pub fn indent(&self, row: usize) -> String {
        let text = self.snapshot.slice(self.line(row));
        text[..text.len() - text.trim_start().len()].to_owned()
    }

    pub fn is_blank(&self, row: usize) -> bool {
        self.snapshot.slice(self.line(row)).trim().is_empty()
    }

    fn is_empty_line(&self, offset: usize) -> bool {
        self.line_around(offset).is_empty()
    }

    fn class(&self, offset: usize, is_big: bool) -> Class {
        match self.character(offset) {
            None => Class::Blank,
            Some(character) if character.is_whitespace() => Class::Blank,
            Some(character) if is_big || character.is_alphanumeric() || character == '_' => {
                Class::Word
            }
            Some(_) => Class::Punctuation,
        }
    }

    fn word(&self, from: usize, is_big: bool) -> usize {
        let class = self.class(from, is_big);
        let mut at = from;
        while class != Class::Blank && at < self.end() && self.class(at, is_big) == class {
            at = self.next(at);
        }
        while at < self.end() && self.class(at, is_big) == Class::Blank {
            if at > from && self.is_empty_line(at) {
                break;
            }
            at = self.next(at);
        }
        at
    }

    fn word_back(&self, from: usize, is_big: bool) -> usize {
        let mut at = from;
        while at > self.start && self.class(self.previous(at), is_big) == Class::Blank {
            at = self.previous(at);
            if self.is_empty_line(at) {
                return at;
            }
        }
        if at > self.start {
            let class = self.class(self.previous(at), is_big);
            while at > self.start && self.class(self.previous(at), is_big) == class {
                at = self.previous(at);
            }
        }
        at
    }

    fn word_end(&self, from: usize, is_big: bool) -> usize {
        let mut at = self.next(from);
        while at < self.end() && self.class(at, is_big) == Class::Blank {
            at = self.next(at);
        }
        self.end_of_run(at, is_big)
    }

    fn word_end_back(&self, from: usize, is_big: bool) -> usize {
        let class = self.class(from, is_big);
        let mut at = from;
        while class != Class::Blank && at > self.start && self.class(at, is_big) == class {
            at = self.previous(at);
        }
        while at > self.start && self.class(at, is_big) == Class::Blank && !self.is_empty_line(at) {
            at = self.previous(at);
        }
        at
    }

    /// The last character of the word that an offset is in.
    fn end_of_run(&self, from: usize, is_big: bool) -> usize {
        let class = self.class(from, is_big);
        let mut at = from;
        while self.next(at) < self.end() && self.class(self.next(at), is_big) == class {
            at = self.next(at);
        }
        at
    }

    fn start_of_run(&self, from: usize, is_big: bool) -> usize {
        let class = self.class(from, is_big);
        let start = self.line_around(from).start;
        let mut at = from;
        while at > start && self.class(self.previous(at), is_big) == class {
            at = self.previous(at);
        }
        at
    }

    /// Where `cw` ends, which leaves the space after the word.
    pub fn end_of_words(&self, from: usize, count: usize, is_big: bool) -> usize {
        let first = self.end_of_run(from, is_big);
        (1..count).fold(first, |at, _| self.word_end(at, is_big))
    }

    /// The word that an offset is in, or the next one on its line.
    pub fn word_at(&self, offset: usize) -> Option<Range<usize>> {
        let line = self.line_around(offset);
        let mut at = offset;
        while at < line.end && self.class(at, false) != Class::Word {
            at = self.next(at);
        }
        (at < line.end)
            .then(|| self.start_of_run(at, false)..self.after(self.end_of_run(at, false)))
    }

    pub fn is_on_word(&self, offset: usize, is_big: bool) -> bool {
        self.class(offset, is_big) != Class::Blank
    }

    pub fn find_char(
        &self,
        from: usize,
        find: FindChar,
        count: usize,
        is_repeated: bool,
    ) -> Option<usize> {
        let line = self.line_around(from);
        let step = |at: usize| {
            if find.is_forward {
                (at < line.end).then(|| self.next(at))
            } else {
                (at > line.start).then(|| self.previous(at))
            }
        };
        let mut at = from;
        // `;` after `t` would stay beside the character that it already stopped at.
        if is_repeated && find.is_till && count == 1 {
            let beside = step(at)?;
            if beside < line.end && self.character(beside) == Some(find.character) {
                at = beside;
            }
        }
        let mut found = 0;
        while found < count {
            at = step(at).filter(|at| *at < line.end)?;
            found += usize::from(self.character(at) == Some(find.character));
        }
        Some(match (find.is_till, find.is_forward) {
            (false, _) => at,
            (true, true) => self.previous(at),
            (true, false) => self.next(at),
        })
    }

    /// The bracket that belongs to the first one on the line from an offset on.
    fn matching_bracket(&self, from: usize) -> Option<usize> {
        const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
        let line = self.line_around(from);
        let text = self.snapshot.slice(from.min(line.end)..line.end);
        let (index, bracket) = text
            .char_indices()
            .find(|(_, c)| PAIRS.iter().any(|(open, close)| c == open || c == close))?;
        let at = from + index;
        let (open, close) = PAIRS
            .into_iter()
            .find(|(open, close)| bracket == *open || bracket == *close)?;
        if bracket == open {
            self.closing(at + open.len_utf8(), open, close, 1)
        } else {
            self.opening(at, open, close, 1)
        }
    }

    fn closing(&self, from: usize, open: char, close: char, levels: usize) -> Option<usize> {
        let text = self.snapshot.slice(from..self.end());
        let mut depth = levels;
        for (index, character) in text.char_indices() {
            if character == open {
                depth += 1;
            } else if character == close {
                depth -= 1;
                if depth == 0 {
                    return Some(from + index);
                }
            }
        }
        None
    }

    fn opening(&self, before: usize, open: char, close: char, levels: usize) -> Option<usize> {
        let text = self.snapshot.slice(self.start..before);
        let mut depth = levels;
        for (index, character) in text.char_indices().rev() {
            if character == close {
                depth += 1;
            } else if character == open {
                depth -= 1;
                if depth == 0 {
                    return Some(self.start + index);
                }
            }
        }
        None
    }

    fn paragraph(&self, from: usize) -> usize {
        let last = self.last_row();
        let mut row = self.row(from);
        while row < last && self.is_blank(row) {
            row += 1;
        }
        while row < last && !self.is_blank(row) {
            row += 1;
        }
        if self.is_blank(row) {
            self.line(row).start
        } else {
            self.end()
        }
    }

    fn paragraph_back(&self, from: usize) -> usize {
        let first = self.first_row();
        let mut row = self.row(from);
        while row > first && self.is_blank(row) {
            row -= 1;
        }
        while row > first && !self.is_blank(row) {
            row -= 1;
        }
        self.line(row).start
    }

    /// The rows around one that are all blank, or all not.
    fn rows_like(&self, row: usize) -> Range<usize> {
        let is_blank = self.is_blank(row);
        let mut rows = row..row + 1;
        while rows.start > self.first_row() && self.is_blank(rows.start - 1) == is_blank {
            rows.start -= 1;
        }
        while rows.end <= self.last_row() && self.is_blank(rows.end) == is_blank {
            rows.end += 1;
        }
        rows
    }

    /// Where the sentences of some rows start. Rows without text are one of their own.
    fn sentences(&self, rows: &Range<usize>) -> Vec<usize> {
        let start = self.first_nonblank(rows.start);
        let end = self.line(rows.end - 1).end;
        let text = self.snapshot.slice(start..end);
        let mut starts = vec![start];
        let mut characters = text.char_indices().peekable();
        while let Some((_, character)) = characters.next() {
            if !matches!(character, '.' | '!' | '?') {
                continue;
            }
            while characters
                .next_if(|(_, c)| matches!(c, ')' | ']' | '"' | '\''))
                .is_some()
            {}
            let mut has_space = false;
            while characters.next_if(|(_, c)| c.is_whitespace()).is_some() {
                has_space = true;
            }
            if let Some((index, _)) = characters.peek()
                && has_space
            {
                starts.push(start + index);
            }
        }
        starts
    }

    fn sentence(&self, from: usize) -> usize {
        let rows = self.rows_like(self.row(from));
        let next = self.sentences(&rows).into_iter().find(|at| *at > from);
        next.unwrap_or_else(|| {
            if rows.end > self.last_row() {
                self.end()
            } else {
                self.first_nonblank(rows.end)
            }
        })
    }

    fn sentence_back(&self, from: usize) -> usize {
        let rows = self.rows_like(self.row(from));
        let before = |starts: Vec<usize>| starts.into_iter().rfind(|at| *at < from);
        before(self.sentences(&rows))
            .or_else(|| {
                let above = rows.start.checked_sub(1)?;
                (above >= self.first_row())
                    .then(|| before(self.sentences(&self.rows_like(above))))
                    .flatten()
            })
            .unwrap_or(self.start)
    }

    /// Where a motion leads that needs nothing but the text. `None` when it cannot go there.
    pub fn target(&self, motion: Motion, from: usize, count: Option<usize>) -> Option<usize> {
        let row = self.row(from);
        let line = self.line(row);
        let times = count.unwrap_or(1);
        let repeat = |step: &dyn Fn(usize) -> usize| {
            let mut at = from;
            for _ in 0..times {
                let next = step(at);
                if next == at {
                    break;
                }
                at = next;
            }
            at
        };
        let below = |rows: usize| (row + rows <= self.last_row()).then_some(row + rows);
        Some(match motion {
            Motion::Left => repeat(&|at| self.previous(at).max(line.start)),
            Motion::Right => repeat(&|at| self.next(at).min(line.end)),
            Motion::Back => repeat(&|at| {
                let before = self.previous(at);
                let above = self.line_around(before);
                if before == above.end {
                    self.on_character(before)
                } else {
                    before
                }
            }),
            Motion::Forward => repeat(&|at| {
                let next = self.next(at);
                let line = self.line_around(next);
                if next == line.end && !line.is_empty() {
                    self.next(next)
                } else {
                    next
                }
            }),
            Motion::LineStart => line.start,
            Motion::FirstNonblank => self.first_nonblank(row),
            Motion::CurrentLine => self.first_nonblank(below(times - 1)?),
            Motion::NextLine => self.first_nonblank(below(times)?),
            Motion::PreviousLine => {
                let row = row.checked_sub(times)?;
                self.first_nonblank((row >= self.first_row()).then_some(row)?)
            }
            Motion::LineEnd => self.on_character(self.line(below(times - 1)?).end),
            Motion::LastNonblank => {
                let line = self.line(below(times - 1)?);
                let text = self.snapshot.slice(line.clone());
                self.on_character(line.start + text.trim_end().len()).min(
                    self.previous(line.start + text.trim_end().len())
                        .max(line.start),
                )
            }
            Motion::Word { is_big } => repeat(&|at| self.word(at, is_big)),
            Motion::WordBack { is_big } => repeat(&|at| self.word_back(at, is_big)),
            Motion::WordEnd { is_big } => repeat(&|at| self.word_end(at, is_big)),
            Motion::WordEndBack { is_big } => repeat(&|at| self.word_end_back(at, is_big)),
            Motion::Char(find) => self.find_char(from, find, times, false)?,
            Motion::GoTo => {
                let row = count.map_or(self.last_row(), |count| self.first_row() + count - 1);
                self.first_nonblank(row.min(self.last_row()))
            }
            Motion::GoToFirst => {
                self.first_nonblank((self.first_row() + times - 1).min(self.last_row()))
            }
            Motion::Bracket => self.matching_bracket(from)?,
            Motion::Paragraph => repeat(&|at| self.paragraph(at)),
            Motion::ParagraphBack => repeat(&|at| self.paragraph_back(at)),
            Motion::Sentence => repeat(&|at| self.sentence(at)),
            Motion::SentenceBack => repeat(&|at| self.sentence_back(at)),
            _ => return None,
        })
    }

    pub fn rows_span(&self, first: usize, last: usize) -> Span {
        Span {
            range: self.line(first).start..self.line(last).end,
            is_lines: true,
        }
    }

    /// What an operator works on that got a motion.
    pub fn span(&self, from: usize, to: usize, motion: Motion) -> Span {
        let (start, end) = (from.min(to), from.max(to));
        let (first, last) = (self.row(start), self.row(end));
        let chars = |range| Span {
            range,
            is_lines: false,
        };
        match motion.extent() {
            Extent::Lines => self.rows_span(first, last),
            Extent::Inclusive => chars(start..self.after(end)),
            Extent::Exclusive if first < last => {
                let is_word = matches!(motion, Motion::Word { .. });
                let line = self.line(last);
                let is_at_start = end == line.start || is_word && end <= self.first_nonblank(last);
                if !is_at_start {
                    return chars(start..end);
                }
                let has_indent_before = start <= self.first_nonblank(first);
                if !is_word && has_indent_before {
                    self.rows_span(first, last - 1)
                } else {
                    chars(start..self.line(last - 1).end.max(start))
                }
            }
            Extent::Exclusive => chars(start..end),
        }
    }

    pub fn object(&self, object: Object, from: usize, count: usize) -> Option<Span> {
        let around = object.is_around;
        let chars = |range| {
            Some(Span {
                range,
                is_lines: false,
            })
        };
        match object.kind {
            ObjectKind::Word { is_big } => chars(self.words(from, is_big, around, count)),
            ObjectKind::Sentence => {
                let rows = self.rows_like(self.row(from));
                let starts = self.sentences(&rows);
                let index = starts.iter().rposition(|at| *at <= from).unwrap_or(0);
                let end = starts
                    .get(index + count)
                    .copied()
                    .unwrap_or_else(|| self.line(rows.end - 1).end);
                let range = starts[index]..end;
                let text = self.snapshot.slice(range.clone());
                let end = if around {
                    range.end
                } else {
                    range.start + text.trim_end().len()
                };
                chars(range.start..end)
            }
            ObjectKind::Paragraph => {
                let mut rows = self.rows_like(self.row(from));
                let mut wanted = if around { count * 2 } else { count } - 1;
                while wanted > 0 && rows.end <= self.last_row() {
                    rows.end = self.rows_like(rows.end).end;
                    wanted -= 1;
                }
                if around && wanted > 0 && rows.start > self.first_row() {
                    rows.start = self.rows_like(rows.start - 1).start;
                }
                Some(self.rows_span(rows.start, rows.end - 1))
            }
            ObjectKind::Quotes(quote) => {
                let line = self.line_around(from);
                let text = self.snapshot.slice(line.clone());
                let mut quotes = Vec::new();
                let mut is_escaped = false;
                for (index, character) in text.char_indices() {
                    if character == quote && !is_escaped {
                        quotes.push(line.start + index);
                    }
                    is_escaped = character == '\\' && !is_escaped;
                }
                let pair = quotes
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .find(|pair| from <= pair[1])?;
                if !around {
                    return chars(pair[0] + quote.len_utf8()..pair[1]);
                }
                let end = pair[1] + quote.len_utf8();
                let after = &text[end - line.start..];
                let spaces = after.len() - after.trim_start().len();
                chars(pair[0]..end + spaces)
            }
            ObjectKind::Brackets(open, close) => {
                let is_on = |bracket| self.character(from) == Some(bracket);
                let start = if is_on(open) && count == 1 {
                    from
                } else {
                    self.opening(from, open, close, count)?
                };
                let end = if is_on(close) && count == 1 {
                    from
                } else {
                    self.closing(start + open.len_utf8(), open, close, 1)?
                };
                if around {
                    chars(start..end + close.len_utf8())
                } else {
                    chars(start + open.len_utf8()..end)
                }
            }
        }
    }

    fn words(&self, from: usize, is_big: bool, around: bool, count: usize) -> Range<usize> {
        let line = self.line_around(from);
        let end_of = |at: usize| self.after(self.end_of_run(at, is_big)).min(line.end);
        let mut start = self.start_of_run(from, is_big);
        let starts_blank = self.class(from, is_big) == Class::Blank;
        let runs = if around { count * 2 } else { count };
        let mut end = start;
        for _ in 0..runs {
            if end < line.end {
                end = end_of(end);
            }
        }
        // Without a space after the word, the one before it goes.
        let ends_blank = end > start && self.class(self.previous(end), is_big) == Class::Blank;
        if around && !starts_blank && !ends_blank && start > line.start {
            let before = self.previous(start);
            if self.class(before, is_big) == Class::Blank {
                start = self.start_of_run(before, is_big);
            }
        }
        start..end
    }

    pub fn clip(&self, offset: usize) -> usize {
        self.snapshot
            .clip_offset(offset, Bias::Left)
            .max(self.start)
    }
}
