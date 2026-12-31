use std::ops::Range;

use markdown::{ClockTime, Date, Repeat, RepeatUnit};

/// What a line such as "Pay rent every month on the 5th" says.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickAddText {
    pub title: String,
    pub due: Option<Date>,
    pub time: Option<ClockTime>,
    pub repeat: Option<Repeat>,
    /// The parts of the line that say when, from the first to the last.
    pub found: Vec<Range<usize>>,
}

const WEEKDAYS: [&str; 7] = [
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// The words of a line. Those that say when are taken out one after the other.
struct Words<'a> {
    left: Vec<Word<'a>>,
    /// The words that were taken out.
    found: Vec<Place>,
}

/// Where a word was in the line.
#[derive(Clone, Copy)]
struct Place {
    index: usize,
    start: usize,
    end: usize,
}

struct Word<'a> {
    /// The brackets that were around words before it.
    open: String,
    text: &'a str,
    /// The brackets that were around words after it.
    close: String,
    plain: String,
    /// Whether no space was before it.
    is_joined: bool,
    place: Place,
}

impl<'a> Word<'a> {
    fn new(text: &'a str, is_joined: bool, place: Place) -> Self {
        Self {
            open: String::new(),
            text,
            close: String::new(),
            plain: plain(text),
            is_joined,
            place,
        }
    }
}

fn plain(text: &str) -> String {
    let plain = text.trim_matches([',', '.', ';', '!', '?', '(', ')']);
    plain.to_lowercase()
}

/// Where the end of a span such as "10am-11am" starts.
fn end_of_span(text: &str) -> Option<usize> {
    let dash = text.find(['-', '–'])?;
    let is_time = |text| time(&[&plain(text)]).is_some();
    let after = text[dash..].trim_start_matches(['-', '–']);
    (is_time(&text[..dash]) && is_time(after)).then_some(dash)
}

impl<'a> Words<'a> {
    fn new(text: &'a str) -> Self {
        let mut left = Vec::new();
        for word in text.split_whitespace() {
            let start = word.as_ptr().addr() - text.as_ptr().addr();
            let middle = end_of_span(word).unwrap_or(word.len());
            for range in [0..middle, middle..word.len()] {
                if range.is_empty() {
                    continue;
                }
                let place = Place {
                    index: left.len(),
                    start: start + range.start,
                    end: start + range.end,
                };
                left.push(Word::new(&word[range.clone()], range.start > 0, place));
            }
        }
        Self {
            left,
            found: Vec::new(),
        }
    }

    /// Takes out the first words that `read` understands. It says how many they are.
    fn take<T>(&mut self, read: impl Fn(&[&str]) -> Option<(T, usize)>) -> Option<T> {
        let plain: Vec<_> = self.left.iter().map(|word| word.plain.as_str()).collect();
        let (start, (value, count)) =
            (0..plain.len()).find_map(|start| Some((start, read(&plain[start..])?)))?;
        let taken: Vec<_> = self.left.drain(start..start + count).collect();
        self.found.extend(taken.iter().map(|word| word.place));
        let taken: String = taken.iter().map(|word| word.text).collect();
        let (opened, closed) = (taken.matches('(').count(), taken.matches(')').count());
        if let Some(next) = self.left.get_mut(start) {
            next.open
                .push_str(&"(".repeat(opened.saturating_sub(closed)));
            next.is_joined = false;
        }
        if let Some(before) = start.checked_sub(1).and_then(|at| self.left.get_mut(at)) {
            before
                .close
                .push_str(&")".repeat(closed.saturating_sub(opened)));
        }
        Some(value)
    }

    /// The words that were taken out. Those next to each other are one part.
    fn found(mut self) -> Vec<Range<usize>> {
        self.found.sort_by_key(|place| place.index);
        let parts = self
            .found
            .chunk_by(|left, right| left.index + 1 == right.index);
        let parts = parts.filter_map(|part| Some(part.first()?.start..part.last()?.end));
        parts.collect()
    }

    fn rest(&self) -> String {
        let mut rest = String::new();
        for word in &self.left {
            if !rest.is_empty() && !word.is_joined {
                rest.push(' ');
            }
            rest.extend([&word.open, word.text, &word.close]);
        }
        rest
    }
}

impl QuickAddText {
    pub fn read(text: &str, today: Date) -> Self {
        let mut words = Words::new(text);
        let repeat = words.take(repeat);
        let monthly = repeat.and_then(|repeat| {
            let day = repeat.day_of_month?;
            let this_month = today.add_months(0, day)?;
            match this_month < today {
                true => today.add_months(1, day),
                false => Some(this_month),
            }
        });
        let due = monthly.or_else(|| words.take(|words| day(words, today)));
        let time = words.take(time);
        let needs_day = repeat.is_some() || time.is_some();
        Self {
            title: words.rest(),
            due: due.or(needs_day.then_some(today)),
            time,
            repeat,
            found: words.found(),
        }
    }

    /// The time that a field for only a time says, such as "9am", "14:30" or "9".
    pub fn read_time(text: &str) -> Option<ClockTime> {
        let mut words = Words::new(text);
        let time = words.take(time).or_else(|| {
            words.take(|words| {
                let hour = words.first()?.parse().ok()?;
                Some((ClockTime::new(hour, 0)?, 1))
            })
        })?;
        words.left.is_empty().then_some(time)
    }
}

fn unit(word: &str) -> Option<RepeatUnit> {
    match word.strip_suffix('s').unwrap_or(word) {
        "day" => Some(RepeatUnit::Day),
        "week" => Some(RepeatUnit::Week),
        "month" => Some(RepeatUnit::Month),
        "year" => Some(RepeatUnit::Year),
        _ => None,
    }
}

fn repeat(words: &[&str]) -> Option<(Repeat, usize)> {
    let repeat = |unit, interval, day_of_month| Repeat {
        unit,
        interval,
        day_of_month,
        when_done: false,
    };
    let adverb = match *words.first()? {
        "daily" => Some(RepeatUnit::Day),
        "weekly" => Some(RepeatUnit::Week),
        "monthly" => Some(RepeatUnit::Month),
        "yearly" => Some(RepeatUnit::Year),
        "every" => None,
        _ => return None,
    };
    if let Some(unit) = adverb {
        return Some((repeat(unit, 1, None), 1));
    }
    let next = *words.get(1)?;
    if WEEKDAYS.contains(&next) {
        return Some((repeat(RepeatUnit::Week, 1, None), 1));
    }
    if let Ok(interval) = next.parse::<u32>() {
        let unit = unit(words.get(2)?)?;
        return Some((repeat(unit, interval.max(1), None), 3));
    }
    let unit = unit(next)?;
    if let [_, _, "on", "the", day, ..] = words
        && unit == RepeatUnit::Month
        && let Some(day) = day_of_month(day)
    {
        return Some((repeat(unit, 1, Some(day)), 5));
    }
    Some((repeat(unit, 1, None), 2))
}

fn day_of_month(word: &str) -> Option<u8> {
    let digits = word.trim_end_matches(|letter: char| letter.is_ascii_alphabetic());
    let is_ordinal = matches!(&word[digits.len()..], "" | "st" | "nd" | "rd" | "th");
    let day: u8 = digits.parse().ok()?;
    (is_ordinal && digits.len() <= 2).then_some(day.clamp(1, 31))
}

fn day(words: &[&str], today: Date) -> Option<(Date, usize)> {
    let named = |word: &str| match word {
        "today" => Some(today),
        "tomorrow" => today.add_days(1),
        _ => Date::parse(word),
    };
    let weekday = |word: &str| {
        let index = WEEKDAYS.iter().position(|weekday| *weekday == word)?;
        let days = (index as i64 - i64::from(today.weekday())).rem_euclid(7);
        today.add_days(if days == 0 { 7 } else { days })
    };
    match words {
        ["on" | "next", word, ..] if weekday(word).is_some() => Some((weekday(word)?, 2)),
        ["on", word, ..] if Date::parse(word).is_some() => Some((Date::parse(word)?, 2)),
        [word, ..] => Some((named(word).or_else(|| weekday(word))?, 1)),
        [] => None,
    }
}

fn time(words: &[&str]) -> Option<(ClockTime, usize)> {
    if let ["at", rest @ ..] = words {
        let (time, count) = time(rest)?;
        return Some((time, count + 1));
    }
    let word = *words.first()?;
    let half = |word: &str| match word {
        "am" => Some(0),
        "pm" => Some(12),
        _ => None,
    };
    let split = word
        .len()
        .checked_sub(2)
        .filter(|at| word.is_char_boundary(*at));
    let joined = split.and_then(|at| Some((&word[..at], half(&word[at..])?, 1)));
    let apart = || Some((word, half(words.get(1)?)?, 2));
    let Some((digits, half, count)) = joined.or_else(apart) else {
        let (hour, minute) = word.split_once(':')?;
        return Some((clock_time(hour, minute, 23)?, 1));
    };
    let (hour, minute) = digits.split_once(':').unwrap_or((digits, "00"));
    let time = clock_time(hour, minute, 12).filter(|time| time.hour() > 0)?;
    Some((
        ClockTime::new(time.hour() % 12 + half, time.minute())?,
        count,
    ))
}

fn clock_time(hour: &str, minute: &str, last_hour: u8) -> Option<ClockTime> {
    let is_number = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if !is_number(hour) || !is_number(minute) || minute.len() != 2 || hour.len() > 2 {
        return None;
    }
    let hour = hour.parse().ok().filter(|hour| *hour <= last_hour)?;
    ClockTime::new(hour, minute.parse().ok()?)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    /// The title, then the day, the time and the repeat that were found.
    fn read(text: &str) -> String {
        let today = Date::parse("2026-03-04").unwrap();
        let read = QuickAddText::read(text, today);
        let parts = [
            Some(read.title),
            read.due.map(|due| due.to_string()),
            read.time.map(|time| time.to_string()),
            read.repeat.map(|repeat| repeat.to_string()),
        ];
        let parts: Vec<_> = parts.into_iter().flatten().collect();
        parts.join(" | ")
    }

    #[test]
    fn the_parts_that_say_when_are_found() {
        let today = Date::parse("2026-03-04").unwrap();
        let text = "Olá (friday night) às 9am every week, 10am";
        let found = QuickAddText::read(text, today).found.into_iter();
        let found: Vec<_> = found.map(|range| &text[range]).collect();
        assert_eq!(found, ["(friday", "9am every week,"]);
    }

    #[test]
    fn words_say_when() {
        let cases = [
            ("Buy milk", "Buy milk"),
            ("Call Ana tomorrow at 9am", "Call Ana | 2026-03-05 | 09:00"),
            ("Call Ana at 2:30 pm", "Call Ana | 2026-03-04 | 14:30"),
            ("Lunch 12pm today", "Lunch | 2026-03-04 | 12:00"),
            ("Party 12am", "Party | 2026-03-04 | 00:00"),
            ("Plan 14:05 on friday", "Plan | 2026-03-06 | 14:05"),
            ("Review next Wednesday", "Review | 2026-03-11"),
            ("Review 2026-04-01", "Review | 2026-04-01"),
            (
                "Pay rent every month on the 5th",
                "Pay rent | 2026-03-05 | every month on the 5th",
            ),
            (
                "Pay every month on the 3rd",
                "Pay | 2026-04-03 | every month on the 3rd",
            ),
            (
                "Pay every month on the 40th",
                "Pay | 2026-03-31 | every month on the 31st",
            ),
            ("Meet 10am-11am", "Meet -11am | 2026-03-04 | 10:00"),
            (
                "Meet 9am 14:00-15:00",
                "Meet 14:00-15:00 | 2026-03-04 | 09:00",
            ),
            ("Dinner (friday)", "Dinner | 2026-03-06"),
            ("Dinner (friday night)", "Dinner (night) | 2026-03-06"),
            (
                "Dinner (at home, 8pm)",
                "Dinner (at home,) | 2026-03-04 | 20:00",
            ),
            ("Read mid-friday (draft)", "Read mid-friday (draft)"),
            ("Water every 3 days", "Water | 2026-03-04 | every 3 days"),
            ("Report every Friday", "Report | 2026-03-06 | every week"),
            (
                "Stretch daily 7:15",
                "Stretch | 2026-03-04 | 07:15 | every day",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(read(text), expected, "{text}");
        }
    }
}
