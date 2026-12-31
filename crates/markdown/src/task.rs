use std::ops::Range;

use crate::{
    ClockTime, Date,
    chars::{is_blank, is_letter_or_number, is_script_whitespace},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reminder {
    /// Absent when the reminder is on the due date.
    pub date: Option<Date>,
    pub time: ClockTime,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepeatUnit {
    Day,
    Week,
    Month,
    Year,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Repeat {
    pub unit: RepeatUnit,
    pub interval: u32,
    pub day_of_month: Option<u8>,
    /// Counts from the day the task was done instead of from its due date.
    pub when_done: bool,
}

/// What a task line says besides its checkbox.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskFields {
    /// The text without the date tokens and the block id, with single spaces.
    pub title: String,
    pub due: Option<Date>,
    pub time: Option<ClockTime>,
    pub reminder: Option<Reminder>,
    pub repeat: Option<Repeat>,
    pub done: Option<Date>,
}

pub(crate) struct TaskLine {
    /// Offset of the opening bracket in the line.
    pub(crate) marker: usize,
    pub(crate) checked: bool,
    /// The title and the tokens, without the block id after them.
    pub(crate) text: Range<usize>,
    pub(crate) fields: TaskFields,
    pub(crate) tokens: Tokens,
}

/// Where the line has the token of each field.
#[derive(Default)]
pub(crate) struct Tokens {
    pub(crate) due: Option<Range<usize>>,
    pub(crate) reminder: Option<Range<usize>>,
    pub(crate) repeat: Option<Range<usize>>,
    pub(crate) done: Option<Range<usize>>,
}

/// Parses a list item with a checkbox, also inside quotes. `line` has no line ending.
pub(crate) fn parse_line(line: &str) -> Option<TaskLine> {
    let marker = scan_marker(line)?;
    let checked = line.as_bytes()[marker + 1] != b' ';
    let body = line[marker + 3..].trim_start_matches([' ', '\t']);
    let start = line.len() - body.len();
    let text = start..start + without_block_id(body).len();
    let (fields, tokens) = parse_fields(line, text.clone());
    Some(TaskLine {
        marker,
        checked,
        text,
        fields,
        tokens,
    })
}

fn scan_marker(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let skip_blanks = |mut at: usize| {
        while bytes.get(at).copied().is_some_and(is_blank) {
            at += 1;
        }
        at
    };
    let mut at = skip_blanks(0);
    while bytes.get(at) == Some(&b'>') {
        at = skip_blanks(at + 1);
    }
    let digits = bytes[at..]
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let is_marker = match bytes.get(at + digits)? {
        b'-' | b'*' | b'+' => digits == 0,
        b'.' | b')' => (1..=9).contains(&digits),
        _ => false,
    };
    let after = at + digits + 1;
    let start = skip_blanks(after);
    let is_checkbox = is_marker
        && start > after
        && matches!(
            bytes[start..],
            [b'[', b' ' | b'x' | b'X', b']'] | [b'[', b' ' | b'x' | b'X', b']', b' ' | b'\t', ..]
        );
    is_checkbox.then_some(start)
}

fn without_block_id(body: &str) -> &str {
    let trimmed = body.trim_end_matches(is_script_whitespace);
    let before = trimmed.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '-');
    if before.len() == trimmed.len() {
        return body;
    }
    let Some(text) = before.strip_suffix('^') else {
        return body;
    };
    let content = text.trim_end_matches(is_script_whitespace);
    if content.len() == text.len() {
        body
    } else {
        content
    }
}

fn parse_fields(line: &str, text: Range<usize>) -> (TaskFields, Tokens) {
    let mut fields = TaskFields::default();
    let mut tokens = Tokens::default();
    let mut rest = line[text.clone()].to_owned();
    let take = |rest: &mut String, token: Range<usize>| {
        rest.replace_range(token.clone(), &" ".repeat(token.len()));
        Some(text.start + token.start..text.start + token.end)
    };
    if let Some((range, (date, time))) = find_token(&rest, '📅', scan_due)
        && let Some(date) = date.value()
        && time.is_none_or(|time| time.value().is_some())
    {
        fields.due = Some(date);
        fields.time = time.and_then(|time| time.value());
        tokens.due = take(&mut rest, range);
    }
    if let Some((range, (date, time))) = find_token(&rest, '⏰', scan_reminder)
        && let Some(time) = time.value()
        && date.is_none_or(|date| date.value().is_some())
    {
        let date = date.and_then(|date| date.value());
        fields.reminder = Some(Reminder {
            date: date.filter(|date| Some(*date) != fields.due),
            time,
        });
        tokens.reminder = take(&mut rest, range);
    }
    if let Some((range, repeat)) = find_token(&rest, '🔁', scan_repeat) {
        fields.repeat = Some(repeat);
        tokens.repeat = take(&mut rest, range);
    }
    if let Some((range, date)) = find_token(&rest, '✅', scan_date)
        && let Some(date) = date.value()
    {
        fields.done = Some(date);
        tokens.done = take(&mut rest, range);
    }
    fields.title = collapse_whitespace(&rest);
    (fields, tokens)
}

pub(crate) fn collapse_whitespace(text: &str) -> String {
    let mut output = String::with_capacity(text.len());
    for word in text
        .split(is_script_whitespace)
        .filter(|word| !word.is_empty())
    {
        if !output.is_empty() {
            output.push(' ');
        }
        output.push_str(word);
    }
    output
}

/// Finds the first `emoji` that a well-formed token follows. The token may still hold a date
/// that does not exist, which hides later tokens of the same kind.
fn find_token<T>(
    text: &str,
    emoji: char,
    scan: impl Fn(&str) -> Option<(T, usize)>,
) -> Option<(Range<usize>, T)> {
    text.match_indices(emoji).find_map(|(start, emoji)| {
        let after = &text[start + emoji.len()..];
        let body = after.strip_prefix('\u{fe0f}').unwrap_or(after);
        let body = body.trim_start_matches(is_script_whitespace);
        let (value, len) = scan(body)?;
        let end = text.len() - body.len() + len;
        Some((start..end, value))
    })
}

#[derive(Clone, Copy)]
struct DateDigits(u16, u8, u8);

impl DateDigits {
    fn value(self) -> Option<Date> {
        Date::new(self.0, self.1, self.2)
    }
}

#[derive(Clone, Copy)]
struct TimeDigits(u8, u8);

impl TimeDigits {
    fn value(self) -> Option<ClockTime> {
        ClockTime::new(self.0, self.1)
    }
}

fn scan_digits(text: &str, separator: u8, widths: &[usize]) -> Option<([u16; 3], usize)> {
    let bytes = text.as_bytes();
    let mut values = [0; 3];
    let mut at = 0;
    for (index, width) in widths.iter().enumerate() {
        if index > 0 {
            if bytes.get(at) != Some(&separator) {
                return None;
            }
            at += 1;
        }
        for byte in bytes.get(at..at + width)? {
            if !byte.is_ascii_digit() {
                return None;
            }
            values[index] = values[index] * 10 + u16::from(byte - b'0');
        }
        at += width;
    }
    Some((values, at))
}

fn scan_date(text: &str) -> Option<(DateDigits, usize)> {
    let ([year, month, day], len) = scan_digits(text, b'-', &[4, 2, 2])?;
    Some((DateDigits(year, month as u8, day as u8), len))
}

fn scan_time(text: &str) -> Option<(TimeDigits, usize)> {
    let ([hour, minute, _], len) = scan_digits(text, b':', &[2, 2])?;
    Some((TimeDigits(hour as u8, minute as u8), len))
}

/// Skips at least one whitespace character and returns how many bytes it took.
fn skip_whitespace(text: &str) -> Option<usize> {
    let len = text.len() - text.trim_start_matches(is_script_whitespace).len();
    (len > 0).then_some(len)
}

fn scan_due(text: &str) -> Option<((DateDigits, Option<TimeDigits>), usize)> {
    let (date, len) = scan_date(text)?;
    let time = skip_whitespace(&text[len..]).and_then(|skip| {
        let (time, time_len) = scan_time(&text[len + skip..])?;
        Some((time, len + skip + time_len))
    });
    Some(match time {
        Some((time, end)) => ((date, Some(time)), end),
        None => ((date, None), len),
    })
}

fn scan_reminder(text: &str) -> Option<((Option<DateDigits>, TimeDigits), usize)> {
    if let Some((time, len)) = scan_time(text) {
        return Some(((None, time), len));
    }
    let (date, len) = scan_date(text)?;
    let start = len + skip_whitespace(&text[len..])?;
    let (time, len) = scan_time(&text[start..])?;
    Some(((Some(date), time), start + len))
}

fn scan_repeat(text: &str) -> Option<(Repeat, usize)> {
    let word = |at: usize, word: &str| {
        text.as_bytes()
            .get(at..at + word.len())
            .is_some_and(|found| found.eq_ignore_ascii_case(word.as_bytes()))
            .then_some(at + word.len())
    };
    let next_word = |at: usize, next: &str| word(at + skip_whitespace(&text[at..])?, next);
    let finish = |repeat: Repeat, end: usize| {
        let ends_word = |end: &usize| !text[*end..].starts_with(is_letter_or_number);
        let when_done = next_word(end, "when")
            .and_then(|at| next_word(at, "done"))
            .filter(ends_word);
        when_done
            .map(|end| {
                let repeat = Repeat {
                    when_done: true,
                    ..repeat
                };
                (repeat, end)
            })
            .or_else(|| ends_word(&end).then_some((repeat, end)))
    };
    let repeat = |unit, interval, day_of_month| Repeat {
        unit,
        interval,
        day_of_month,
        when_done: false,
    };

    let adverbs = [
        ("daily", RepeatUnit::Day),
        ("weekly", RepeatUnit::Week),
        ("monthly", RepeatUnit::Month),
        ("yearly", RepeatUnit::Year),
    ];
    for (adverb, unit) in adverbs {
        if let Some(end) = word(0, adverb) {
            return finish(repeat(unit, 1, None), end);
        }
    }

    let mut at = word(0, "every")?;
    at += skip_whitespace(&text[at..])?;
    let digits = text[at..].bytes().take_while(u8::is_ascii_digit).count();
    let mut interval = 1;
    if digits > 0 {
        interval = text[at..at + digits].parse().unwrap_or(u32::MAX).max(1);
        at += digits;
        at += skip_whitespace(&text[at..])?;
    }
    let units = [
        ("day", RepeatUnit::Day),
        ("week", RepeatUnit::Week),
        ("month", RepeatUnit::Month),
        ("year", RepeatUnit::Year),
    ];
    let (unit, singular) = units
        .into_iter()
        .find_map(|(name, unit)| Some((unit, word(at, name)?)))?;
    let unit_end = word(singular, "s").unwrap_or(singular);

    let day_start = next_word(unit_end, "on")
        .and_then(|at| next_word(at, "the"))
        .and_then(|at| Some(at + skip_whitespace(&text[at..])?));
    if let Some(start) = day_start {
        let digits = text[start..].bytes().take_while(u8::is_ascii_digit).count();
        if (1..=2).contains(&digits) {
            let end = start + digits;
            let day = text[start..end]
                .parse()
                .ok()
                .filter(|day| unit == RepeatUnit::Month && (1..=31).contains(day));
            let suffix_end = ["st", "nd", "rd", "th"]
                .into_iter()
                .find_map(|suffix| word(end, suffix));
            let found = suffix_end
                .into_iter()
                .chain([end])
                .find_map(|end| finish(repeat(unit, interval, day), end));
            if found.is_some() {
                return found;
            }
        }
    }
    finish(repeat(unit, interval, None), unit_end)
}
