use std::ops::Range;

const MAX_LINK_BYTES: usize = 2_048;

#[derive(Debug, Default)]
pub(crate) struct PlainText {
    pub text: String,
    runs: Vec<Run>,
}

#[derive(Clone, Copy, Debug)]
struct Run {
    plain: usize,
    source: usize,
}

impl PlainText {
    pub fn parse(body: &str) -> Self {
        let mut plain = Self {
            text: String::with_capacity(body.len()),
            runs: Vec::new(),
        };
        let mut fence: Option<&str> = None;
        let mut start = 0;
        for line in body.split_inclusive('\n') {
            let content = line.trim_start();
            let marker = ["```", "~~~"]
                .into_iter()
                .find(|marker| content.starts_with(marker));
            match (fence, marker) {
                (None, Some(marker)) => fence = Some(marker),
                (Some(open), Some(marker)) if open == marker => fence = None,
                (Some(_), _) => plain.push(body, start..start + line.len()),
                (None, None) => {
                    let prefix = block_prefix(line);
                    plain.push_inline(body, start + prefix..start + line.len());
                }
            }
            start += line.len();
        }
        plain
    }

    pub fn source_range(&self, range: &Range<usize>) -> Range<usize> {
        if range.is_empty() {
            let offset = self.source_offset(range.start);
            return offset..offset;
        }
        self.source_offset(range.start)..self.source_offset(range.end - 1) + 1
    }

    /// What is left of a part of the source.
    pub fn plain_range(&self, source: &Range<usize>) -> Range<usize> {
        let start = self.plain_offset(source.start);
        start..self.plain_offset(source.end).max(start)
    }

    fn plain_offset(&self, source: usize) -> usize {
        let after = self.runs.partition_point(|run| run.source <= source);
        let end = self
            .runs
            .get(after)
            .map_or(self.text.len(), |run| run.plain);
        after
            .checked_sub(1)
            .and_then(|index| self.runs.get(index))
            .map_or(0, |run| (run.plain + (source - run.source)).min(end))
    }

    fn source_offset(&self, plain: usize) -> usize {
        let after = self.runs.partition_point(|run| run.plain <= plain);
        after
            .checked_sub(1)
            .and_then(|index| self.runs.get(index))
            .map_or(plain, |run| run.source + (plain - run.plain))
    }

    fn push(&mut self, body: &str, source: Range<usize>) {
        if source.is_empty() {
            return;
        }
        let plain = self.text.len();
        let continues = self
            .runs
            .last()
            .is_some_and(|run| run.source + (plain - run.plain) == source.start);
        if !continues {
            self.runs.push(Run {
                plain,
                source: source.start,
            });
        }
        self.text.push_str(&body[source]);
    }

    fn push_inline(&mut self, body: &str, source: Range<usize>) {
        let line = &body[..source.end];
        let bytes = line.as_bytes();
        let mut kept = source.start;
        let mut offset = source.start;
        while let Some(found) = bytes[offset..].iter().position(|byte| is_markup(*byte)) {
            let at = offset + found;
            let (visible, next) = match read_markup(line, at) {
                Markup::Text { length } => {
                    offset = at + length;
                    continue;
                }
                Markup::Escape => {
                    self.push(body, kept..at);
                    kept = at + 1;
                    offset = at + 2;
                    continue;
                }
                Markup::Hidden { length } => (at..at, at + length),
                Markup::Link { label, end } => (label, end),
            };
            self.push(body, kept..at);
            if !visible.is_empty() {
                self.push_inline(body, visible);
            }
            kept = next;
            offset = next;
        }
        self.push(body, kept..source.end);
    }
}

enum Markup {
    Text { length: usize },
    Escape,
    Hidden { length: usize },
    Link { label: Range<usize>, end: usize },
}

fn is_markup(byte: u8) -> bool {
    matches!(byte, b'\\' | b'`' | b'*' | b'_' | b'~' | b'=' | b'[' | b'!')
}

fn read_markup(line: &str, at: usize) -> Markup {
    let bytes = line.as_bytes();
    let next = bytes.get(at + 1).copied();
    match bytes[at] {
        b'\\' if next.is_some_and(|byte| byte.is_ascii_punctuation()) => Markup::Escape,
        b'!' if next == Some(b'[') => Markup::Hidden { length: 1 },
        b'[' => read_link(line, at).unwrap_or(Markup::Text { length: 1 }),
        marker @ (b'`' | b'*' | b'_' | b'~' | b'=') => {
            let length = bytes[at..]
                .iter()
                .take_while(|byte| **byte == marker)
                .count();
            let before = line[..at].chars().next_back();
            let after = line[at + length..].chars().next();
            if is_delimiter(marker, length, before, after) {
                Markup::Hidden { length }
            } else {
                Markup::Text { length }
            }
        }
        _ => Markup::Text { length: 1 },
    }
}

fn is_delimiter(marker: u8, length: usize, before: Option<char>, after: Option<char>) -> bool {
    let spaced = |side: Option<char>| side.is_none_or(char::is_whitespace);
    let in_word = |side: Option<char>| side.is_some_and(char::is_alphanumeric);
    match marker {
        b'`' => true,
        b'~' if length < 2 => false,
        b'=' if length != 2 => false,
        b'_' | b'=' if in_word(before) && in_word(after) => false,
        _ => length <= 3 && !(spaced(before) && spaced(after)),
    }
}

fn read_link(line: &str, at: usize) -> Option<Markup> {
    if line[at..].starts_with("[[") {
        let start = at + 2;
        let end = start + find_within_link(line, start, "]]")?;
        let label = line[start..end]
            .find('|')
            .map_or(start, |pipe| start + pipe + 1);
        return Some(Markup::Link {
            label: label..end,
            end: end + 2,
        });
    }
    let close = at + find_within_link(line, at, "]")?;
    if !line[close + 1..].starts_with('(') {
        return None;
    }
    let target = close + 2;
    Some(Markup::Link {
        label: at + 1..close,
        end: target + find_within_link(line, target, ")")? + 1,
    })
}

/// Looks only as far as a link can reach, so a line of open brackets stays linear.
fn find_within_link(line: &str, start: usize, delimiter: &str) -> Option<usize> {
    let bytes = &line.as_bytes()[start..];
    bytes[..bytes.len().min(MAX_LINK_BYTES)]
        .windows(delimiter.len())
        .position(|window| window == delimiter.as_bytes())
}

fn block_prefix(line: &str) -> usize {
    let mut rest = line.trim_start_matches([' ', '\t']);
    while let Some(quoted) = rest.strip_prefix('>') {
        rest = quoted.trim_start_matches([' ', '\t']);
    }
    let rule = rest.trim_end();
    if rule.len() >= 3
        && b"-*_"
            .iter()
            .any(|mark| rule.bytes().all(|byte| byte == *mark))
    {
        return line.len() - (rest.len() - rule.len());
    }
    let heading = rest.trim_start_matches('#');
    if (1..=6).contains(&(rest.len() - heading.len())) && heading.starts_with([' ', '\t']) {
        return line.len() - heading.trim_start_matches([' ', '\t']).len();
    }
    let digits = rest.trim_start_matches(|character: char| character.is_ascii_digit());
    let item = if digits.len() < rest.len() {
        digits.strip_prefix(['.', ')'])
    } else {
        rest.strip_prefix(['-', '*', '+'])
    };
    if let Some(item) = item.and_then(|item| item.strip_prefix([' ', '\t'])) {
        rest = item;
        if let Some(task) = ["[ ] ", "[x] ", "[X] "]
            .iter()
            .find_map(|mark| rest.strip_prefix(mark))
        {
            rest = task;
        }
    }
    line.len() - rest.len()
}
