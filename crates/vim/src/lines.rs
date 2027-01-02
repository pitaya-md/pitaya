//! `:g`, `:sort` and `:normal`, which work on many lines.

use editor::{Bias, ChangeSet, FindQuery, Selection, Snapshot};
use gpui::{Context, Window};
use language::tr;
use std::{
    collections::{HashMap, HashSet},
    ops::Range,
};

use crate::{
    Vim,
    ex::{is_own, name_in, split_unescaped},
    mappings::parse_keys,
    registers::{Search, shared},
    text::Text,
};

/// How many lines `:g` shows when it has nothing to do with them.
const MAX_SHOWN: usize = 10;

/// A line that moves when the text around it changes.
struct Marked {
    /// Where the line break before it starts.
    before: Option<usize>,
    start: usize,
    /// Where the next line starts.
    end: usize,
}

/// Lines that wait for their turn, the first one at the end.
struct Waiting {
    lines: Vec<Marked>,
    /// How far all of them moved since they were marked.
    shift: isize,
}

impl Waiting {
    fn next(&mut self) -> Option<Marked> {
        let line = self.lines.pop()?;
        let now = |offset: usize| offset.wrapping_add_signed(self.shift);
        Some(Marked {
            before: line.before.map(now),
            start: now(line.start),
            end: now(line.end),
        })
    }

    /// Moves the lines with the text. Those after the last change all move by the same distance, so
    /// only the others are looked at.
    fn follow(&mut self, changes: &ChangeSet, after: &Snapshot) {
        let Some(last) = changes.edits().last().map(|edit| edit.range.end) else {
            return;
        };
        let mut touched = Vec::new();
        while let Some(line) = self.next() {
            if line.before.is_some_and(|before| before > last) {
                self.push(line);
                break;
            }
            touched.push(line);
        }
        self.shift += after.len().wrapping_sub(changes.base_len()).cast_signed();
        for line in touched.into_iter().rev() {
            let line = Marked {
                before: line.before.map(|at| changes.map_offset(at, Bias::Left)),
                start: changes.map_offset(line.start, Bias::Right),
                end: changes.map_offset(line.end, Bias::Left),
            };
            // A line that was joined to the one before it is not a line any more.
            let row = after.row_at(line.start);
            let is_alone = after.line_range(row).start == line.start
                || line.before.is_none_or(|before| after.row_at(before) < row);
            if is_alone && line.start < line.end {
                self.push(line);
            }
        }
    }

    fn push(&mut self, line: Marked) {
        let then = |offset: usize| offset.wrapping_add_signed(-self.shift);
        self.lines.push(Marked {
            before: line.before.map(then),
            start: then(line.start),
            end: then(line.end),
        });
    }
}

/// How `:sort` compares lines.
#[derive(Default)]
struct Order {
    is_reversed: bool,
    ignores_case: bool,
    is_unique: bool,
    /// The base of the numbers that count.
    radix: Option<u32>,
    pattern: Option<String>,
}

impl Vim {
    /// `:g/pattern/command` runs a command in each line that has the pattern.
    pub(crate) fn run_in_found(
        &mut self,
        line: &str,
        is_inverted: bool,
        rows: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_in_found {
            return self.show_message(tr!("`:g` cannot run in another `:g`"), cx);
        }
        let (pattern, command) = split_first(line);
        if !pattern.is_empty() {
            shared(cx).search = Some(Search::typed(&pattern, true));
        }
        let Some(search) = shared(cx).search.clone() else {
            return self.show_message(tr!("Type what the lines have, as in `:g/word/d`"), cx);
        };
        let name = name_in(command);
        if !command.is_empty() && !name.is_empty() && !is_own(name, cx) {
            return self.show_message(tr!("`:g` cannot run {name}"), cx);
        }
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let found = match FindQuery::new(&search.pattern, search.options) {
            Ok(query) => query.map_or(Vec::new(), |query| query.find(&snapshot, text.start)),
            Err(error) => return self.show_message(error.to_string(), cx),
        };
        let found: HashSet<_> = found
            .iter()
            .flat_map(|found| text.row(found.start)..=text.row(found.end))
            .collect();
        let rows = rows.unwrap_or(text.first_row()..text.last_row() + 1);
        let rows = rows.filter(|row| found.contains(row) != is_inverted);
        if command.is_empty() {
            let lines = rows
                .take(MAX_SHOWN)
                .map(|row| snapshot.slice(text.line(row)));
            let lines: Vec<_> = lines.collect();
            return self.show_message(lines.join("\n"), cx);
        }
        let marked = rows.map(|row| {
            let line = text.line(row);
            Marked {
                before: (row > text.first_row()).then(|| text.line(row - 1).end),
                start: line.start,
                end: if row < text.last_row() {
                    text.line(row + 1).start
                } else {
                    line.end
                },
            }
        });
        let mut lines: Vec<_> = marked.collect();
        lines.reverse();
        let mut waiting = Waiting { lines, shift: 0 };
        self.is_in_found = true;
        self.start_feeding(cx);
        while self.goes_on(cx)
            && let Some(line) = waiting.next()
        {
            let before = self.snapshot(cx);
            self.select(Selection::caret(line.start), cx);
            self.run_line(command, window, cx);
            let changes = self.buffer(cx).read(cx).changes_since(&before);
            waiting.follow(&changes, &self.snapshot(cx));
        }
        self.end_feeding(window, cx);
        self.is_in_found = false;
    }

    /// `:normal keys` presses keys, in each line of a range when there is one.
    pub(crate) fn run_normal(
        &mut self,
        line: &str,
        rows: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let plain = line.strip_prefix('!');
        let keys = parse_keys(plain.unwrap_or(line).trim_start());
        if keys.is_empty() {
            return self.show_message(tr!("Type the keys to press, as in `:normal dw`"), cx);
        }
        let is_plain = plain.is_some();
        let Some(rows) = rows else {
            return self.feed_whole(&keys, is_plain, window, cx);
        };
        self.start_feeding(cx);
        for row in rows {
            let snapshot = self.snapshot(cx);
            let text = self.text(&snapshot, cx);
            if row > text.last_row() || !self.goes_on(cx) {
                break;
            }
            let start = text.line(row).start;
            self.select(Selection::caret(start), cx);
            self.feed_whole(&keys, is_plain, window, cx);
        }
        self.end_feeding(window, cx);
    }

    /// `:sort` puts lines in order: all of them, or those of a range.
    pub(crate) fn sort(&mut self, line: &str, rows: Option<Range<usize>>, cx: &mut Context<Self>) {
        let Some(order) = Order::parse(line) else {
            return self.show_message(tr!("Not an order: {line}", line = line.trim()), cx);
        };
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let mut rows = rows.unwrap_or(text.first_row()..text.last_row() + 1);
        // What a line break at the end of the text leaves after it is no line to sort.
        if rows.end > text.last_row() && rows.len() > 1 && text.line(rows.end - 1).is_empty() {
            rows.end -= 1;
        }
        let mut found = HashMap::new();
        if let Some(pattern) = &order.pattern {
            let mut search = Search::typed(pattern, true);
            search.options.matches_case = !order.ignores_case;
            match FindQuery::new(&search.pattern, search.options) {
                Ok(Some(query)) => {
                    for range in query.find(&snapshot, text.start) {
                        found
                            .entry(text.row(range.start))
                            .or_insert_with(|| snapshot.slice(range).into_owned());
                    }
                }
                Ok(None) => {}
                Err(error) => return self.show_message(error.to_string(), cx),
            }
        }
        let lines = rows.clone().map(|row| {
            let line = snapshot.slice(text.line(row)).into_owned();
            (line, found.remove(&row))
        });
        let sorted = order.sort(lines.collect());
        let range = text.rows_span(rows.start, rows.end - 1).range;
        let line_break = self.buffer(cx).read(cx).line_ending().as_str();
        let sorted = sorted.join(line_break);
        if snapshot.slice(range.clone()) == sorted {
            return;
        }
        let start = range.start;
        self.edit(
            vec![(range, sorted.into())],
            |_, text: &Text| vec![text.first_nonblank(text.row(start))],
            cx,
        );
    }
}

impl Order {
    fn parse(line: &str) -> Option<Self> {
        let mut order = Self::default();
        let mut rest = line;
        if let Some(after) = rest.strip_prefix('!') {
            order.is_reversed = true;
            rest = after;
        }
        rest = rest.trim_start();
        while let Some(flag) = rest.chars().next() {
            match flag {
                'i' => order.ignores_case = true,
                'u' => order.is_unique = true,
                'n' | 'd' | 'x' | 'o' if order.radix.is_some() => return None,
                'n' | 'd' => order.radix = Some(10),
                'x' => order.radix = Some(16),
                'o' => order.radix = Some(8),
                ' ' => {}
                '/' => {
                    let (pattern, after) = split_first(rest);
                    order.pattern = Some(pattern).filter(|pattern| !pattern.is_empty());
                    rest = after.trim_start();
                    continue;
                }
                _ => return None,
            }
            rest = &rest[1..];
        }
        Some(order)
    }

    /// The lines without a number, or without the pattern, come first and stay as they are.
    fn sort(&self, lines: Vec<(String, Option<String>)>) -> Vec<String> {
        let cased = |text: &str| {
            if self.ignores_case {
                text.to_lowercase()
            } else {
                text.to_owned()
            }
        };
        let (mut others, mut sorted) = (Vec::new(), Vec::new());
        for (line, found) in lines {
            let key = match (&self.pattern, self.radix) {
                (Some(_), _) if found.is_some() => found.map(|found| (0, cased(&found))),
                (_, Some(radix)) => number(&line, radix).map(|number| (number, String::new())),
                (Some(_), None) => None,
                (None, None) => Some((0, cased(&line))),
            };
            match key {
                Some(key) => sorted.push((key, line)),
                None => others.push(line),
            }
        }
        sorted.sort_by(|(a, _), (b, _)| match a.cmp(b) {
            order if self.is_reversed => order.reverse(),
            order => order,
        });
        let sorted = sorted.into_iter().map(|(_, line)| line);
        let mut all: Vec<_> = if self.is_reversed {
            sorted.chain(others).collect()
        } else {
            others.into_iter().chain(sorted).collect()
        };
        if self.is_unique {
            all.dedup();
        }
        all
    }
}

/// The first number in a line.
fn number(line: &str, radix: u32) -> Option<i128> {
    let start = line.find(|c: char| c.is_digit(radix))?;
    let is_negative = line[..start].ends_with('-');
    let mut digits = &line[start..];
    if radix == 16 {
        digits = digits
            .strip_prefix("0x")
            .or(digits.strip_prefix("0X"))
            .unwrap_or(digits);
    }
    let end = digits.find(|c: char| !c.is_digit(radix));
    let digits = &digits[..end.unwrap_or(digits.len())];
    let number = i128::from_str_radix(digits, radix).unwrap_or(i128::MAX);
    Some(if is_negative { -number } else { number })
}

/// The part between the character that a text starts with and the next one, and what is after it.
fn split_first(text: &str) -> (String, &str) {
    let Some(separator) = text.chars().next() else {
        return (String::new(), "");
    };
    let mut is_escaped = false;
    let body = &text[separator.len_utf8()..];
    let end = body.find(|character| {
        let is_end = character == separator && !is_escaped;
        is_escaped = character == '\\' && !is_escaped;
        is_end
    });
    let end = end.unwrap_or(body.len());
    let first = split_unescaped(&text[..separator.len_utf8() + end]);
    let rest = body.get(end + separator.len_utf8()..).unwrap_or_default();
    (first.into_iter().next().unwrap_or_default(), rest)
}
