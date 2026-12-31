use std::{fmt, ops::Range};

use crate::{
    Date, Patch, Repeat, RepeatUnit, TaskFields,
    chars::{is_blank, is_script_whitespace},
    cursor::LineBounds,
    patch::Draft,
    task::{self, TaskLine, collapse_whitespace},
};

/// The result of [`toggle_task`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggledTask {
    pub patch: Patch,
    /// The new due date of a task that repeats. The task then stays open.
    pub next_due: Option<Date>,
}

/// Writes `checked` and `fields` to the task on the line that has `offset`.
///
/// Only the tokens that change are written. A new title writes the whole text again. A time needs
/// a due date and so does a reminder without a date of its own, so both go away without one. An
/// open task gets no done date. Returns nothing when the line is not a task.
pub fn patch_task(
    source: &str,
    offset: usize,
    checked: bool,
    fields: &TaskFields,
) -> Option<Patch> {
    let (line, task) = read_line(source, offset)?;
    Some(write_task(source, line, &task, checked, fields))
}

/// Checks a task as done on `today`, or opens it again.
///
/// A task that repeats moves to its next occurrence after `today` instead, and a reminder with
/// its own date moves by as many days.
pub fn toggle_task(source: &str, offset: usize, today: Date) -> Option<ToggledTask> {
    let (line, task) = read_line(source, offset)?;
    let mut fields = task.fields.clone();
    let next_due = if task.checked {
        None
    } else {
        fields
            .repeat
            .and_then(|repeat| next_due(&repeat, fields.due, today))
    };
    if let Some(next) = next_due {
        let shift = fields.due.unwrap_or(today).days_until(next);
        if let Some(reminder) = &mut fields.reminder {
            reminder.date = reminder.date.and_then(|date| date.add_days(shift));
        }
        fields.due = Some(next);
    } else {
        fields.done = (!task.checked).then_some(today);
    }
    let checked = !task.checked && next_due.is_none();
    Some(ToggledTask {
        patch: write_task(source, line, &task, checked, &fields),
        next_due,
    })
}

fn next_due(repeat: &Repeat, due: Option<Date>, today: Date) -> Option<Date> {
    match due {
        _ if repeat.when_done => repeat.next(today),
        Some(due) => repeat.next_after(due, today),
        None => None,
    }
}

impl Repeat {
    /// The occurrence after `date`. Absent when it is later than the year 9999.
    pub fn next(&self, date: Date) -> Option<Date> {
        self.advance(date, 1)
    }

    /// The first occurrence of a task due on `due` that is later than `today`.
    pub fn next_after(&self, due: Date, today: Date) -> Option<Date> {
        let longest_unit = match self.unit {
            RepeatUnit::Day => 1,
            RepeatUnit::Week => 7,
            RepeatUnit::Month => 31,
            RepeatUnit::Year => 366,
        };
        let longest_step = i64::from(self.interval.max(1)) * longest_unit;
        let mut steps = (due.days_until(today) / longest_step).max(1);
        loop {
            let next = self.advance(due, steps)?;
            if next > today {
                return Some(next);
            }
            steps += 1;
        }
    }

    fn advance(&self, date: Date, steps: i64) -> Option<Date> {
        let amount = i64::from(self.interval.max(1)) * steps;
        match self.unit {
            RepeatUnit::Day => date.add_days(amount),
            RepeatUnit::Week => date.add_days(amount * 7),
            RepeatUnit::Month => date.add_months(amount, self.day_of_month.unwrap_or(date.day())),
            RepeatUnit::Year => date.add_months(amount * 12, date.day()),
        }
    }
}

impl fmt::Display for Repeat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let unit = match self.unit {
            RepeatUnit::Day => "day",
            RepeatUnit::Week => "week",
            RepeatUnit::Month => "month",
            RepeatUnit::Year => "year",
        };
        match self.interval {
            0 | 1 => write!(f, "every {unit}")?,
            interval => write!(f, "every {interval} {unit}s")?,
        }
        if let Some(day) = self.day_of_month {
            let suffix = match (day % 10, day % 100) {
                (_, 11..=13) => "th",
                (1, _) => "st",
                (2, _) => "nd",
                (3, _) => "rd",
                _ => "th",
            };
            write!(f, " on the {day}{suffix}")?;
        }
        if self.when_done {
            f.write_str(" when done")?;
        }
        Ok(())
    }
}

/// Reads the task on the line that has `offset`.
fn read_line(source: &str, offset: usize) -> Option<(Range<usize>, TaskLine)> {
    let start = source.get(..offset)?.rfind('\n').map_or(0, |at| at + 1);
    let line = LineBounds::at(source, start);
    let task = task::parse_line(line.text(source))?;
    Some((line.start..line.end, task))
}

/// The tokens that the fields need, in the order in which new ones are written.
fn tokens(fields: &TaskFields) -> [Option<String>; 4] {
    let due = fields.due.map(|date| match fields.time {
        Some(time) => format!("📅 {date} {time}"),
        None => format!("📅 {date}"),
    });
    let reminder = fields.reminder.map(|reminder| {
        let time = reminder.time;
        match reminder.date.filter(|date| Some(*date) != fields.due) {
            Some(date) => format!("⏰ {date} {time}"),
            None => format!("⏰ {time}"),
        }
    });
    let repeat = fields.repeat.map(|repeat| format!("🔁 {repeat}"));
    let done = fields.done.map(|date| format!("✅ {date}"));
    [due, reminder, repeat, done]
}

fn write_task(
    source: &str,
    line: Range<usize>,
    task: &TaskLine,
    checked: bool,
    fields: &TaskFields,
) -> Patch {
    let mut fields = TaskFields {
        title: collapse_whitespace(&fields.title),
        ..fields.clone()
    };
    if fields.due.is_none() {
        fields.time = None;
        fields.reminder = fields.reminder.filter(|reminder| reminder.date.is_some());
    }
    if !checked && (task.checked || fields.done != task.fields.done) {
        fields.done = None;
    }
    let new = tokens(&fields);

    let after_text = line.len() - task.text.end;
    let mut draft = Draft::new(source, line);
    if checked != task.checked {
        let mark = task.marker + 1;
        draft.replace(mark..mark + 1, if checked { "x" } else { " " });
    }
    if fields.title == task.fields.title {
        let old = tokens(&task.fields);
        let ranges = [
            &task.tokens.due,
            &task.tokens.reminder,
            &task.tokens.repeat,
            &task.tokens.done,
        ];
        let mut changed = Vec::new();
        let mut added = Vec::new();
        for ((old, new), range) in old.iter().zip(&new).zip(ranges) {
            match (range, new) {
                (Some(_), _) if old == new => {}
                (Some(range), _) => changed.push((range.clone(), new)),
                (None, Some(token)) => added.push(token.as_str()),
                (None, None) => {}
            }
        }
        changed.sort_by_key(|(range, _)| range.start);
        for (range, token) in changed.into_iter().rev() {
            match token {
                Some(token) => draft.replace(range, token),
                None => remove_token(&mut draft, task.text.start, range, after_text),
            }
        }
        if !added.is_empty() {
            let end = draft.text().len() - after_text;
            let kept = draft.text()[..end]
                .trim_end_matches(is_script_whitespace)
                .len();
            let kept = kept.max(task.text.start);
            let space = if kept > task.text.start { " " } else { "" };
            draft.replace(kept..end, &format!("{space}{}", added.join(" ")));
        }
    } else {
        let title = Some(fields.title).filter(|title| !title.is_empty());
        let parts: Vec<_> = title.into_iter().chain(new.into_iter().flatten()).collect();
        draft.replace(task.text.clone(), &parts.join(" "));
    }
    fix_space_after_marker(&mut draft, task, after_text);
    draft.finish()
}

/// Removes a token with the blanks before it, or after it when it starts the text.
fn remove_token(draft: &mut Draft, text_start: usize, token: Range<usize>, after_text: usize) {
    let bytes = draft.text().as_bytes();
    let text_end = bytes.len() - after_text;
    let Range { mut start, mut end } = token;
    while start > text_start && is_blank(bytes[start - 1]) {
        start -= 1;
    }
    if start == text_start {
        while end < text_end && is_blank(bytes[end]) {
            end += 1;
        }
    }
    let joins_words = start > text_start && end < text_end && !is_blank(bytes[end]);
    draft.replace(start..end, if joins_words { " " } else { "" });
}

/// A checkbox has a blank before its text, and none when nothing follows it.
fn fix_space_after_marker(draft: &mut Draft, task: &TaskLine, after_text: usize) {
    let checkbox_end = task.marker + 3;
    let is_empty = draft.text().len() - after_text == task.text.start;
    if is_empty && after_text == 0 && !task.text.is_empty() {
        draft.replace(checkbox_end..task.text.start, "");
    } else if !is_empty && task.text.start == checkbox_end {
        draft.replace(checkbox_end..checkbox_end, " ");
    }
}
