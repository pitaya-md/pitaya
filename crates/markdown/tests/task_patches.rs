use markdown::{
    ClockTime, Date, Document, Reminder, Repeat, RepeatUnit, TaskFields, patch_task, toggle_task,
};
use pretty_assertions::assert_eq;
use proptest::prelude::*;

fn date(text: &str) -> Date {
    Date::parse(text).expect("a date")
}

fn fields(line: &str) -> Option<(bool, TaskFields)> {
    let document = Document::parse(line).expect("source fits");
    let task = document.tasks().next()?;
    Some((task.checked, task.fields.clone()))
}

fn toggled(line: &str, today: &str) -> String {
    let patch = toggle_task(line, 0, date(today)).expect("a task").patch;
    patch.apply(line)
}

fn patched(line: &str, change: impl Fn(&mut TaskFields)) -> String {
    let (checked, mut fields) = fields(line).expect("a task");
    change(&mut fields);
    patch_task(line, 0, checked, &fields)
        .expect("a task")
        .apply(line)
}

#[test]
fn toggles_only_the_line_with_the_offset() {
    let source = "a\r\n- [ ] one ^id\r\n- [ ] two\r\n";
    let offset = source.find("one").expect("the task");
    let toggled = toggle_task(source, offset, date("2026-10-11")).expect("a task");
    assert_eq!(toggled.next_due, None);
    assert_eq!(
        toggled.patch.apply(source),
        "a\r\n- [x] one ✅ 2026-10-11 ^id\r\n- [ ] two\r\n"
    );
    assert_eq!(toggle_task(source, 0, date("2026-10-11")), None);
    assert_eq!(toggle_task(source, 999, date("2026-10-11")), None);
}

#[test]
fn moves_a_repeating_task_to_its_next_occurrence() {
    let line =
        "- [ ]  Pay   rent 🔁 every month on the 31st ⏰ 2026-01-30 09:00 📅 2026-01-31 08:00";
    assert_eq!(
        toggled(line, "2026-02-10"),
        "- [ ]  Pay   rent 🔁 every month on the 31st ⏰ 2026-02-27 09:00 📅 2026-02-28 08:00"
    );
    assert_eq!(
        toggled("- [ ] a 📅 2020-01-01 🔁 daily", "2026-10-11"),
        "- [ ] a 📅 2026-10-12 🔁 daily"
    );
    assert_eq!(
        toggled("- [ ] a 🔁 every 2 weeks when done", "2026-10-11"),
        "- [ ] a 🔁 every 2 weeks when done 📅 2026-10-25"
    );
}

#[test]
fn edits_one_token_and_keeps_the_rest_of_the_line() {
    let line = "> 1.  [ ]  Call   Ana  ⏰ 09:00  #x 📅 2026-10-20  [[Note]]  ^id";
    assert_eq!(
        patched(line, |fields| fields.due = Some(date("2026-10-21"))),
        line.replace("10-20", "10-21")
    );
    assert_eq!(
        patched(line, |fields| fields.reminder = None),
        line.replace("  ⏰ 09:00", "")
    );
    assert_eq!(
        patched(line, |fields| fields.due = None),
        "> 1.  [ ]  Call   Ana  #x  [[Note]]  ^id",
        "a reminder without a date needs the due date"
    );
    assert_eq!(
        patched(line, |fields| fields.title = "New\n title".to_owned()),
        "> 1.  [ ]  New title 📅 2026-10-20 ⏰ 09:00  ^id"
    );
    assert_eq!(patched(line, |_| {}), line);
}

/// A second token of the same kind is part of the title until the first one goes away.
fn has_one_token_of_each_kind(line: &str) -> bool {
    ["📅", "⏰", "🔁", "✅"]
        .iter()
        .all(|emoji| line.matches(emoji).count() <= 1)
}

const PIECES: &[&str] = &[
    "a",
    " ",
    "  ",
    "\t",
    "📅 2026-10-20",
    "📅 2026-10-20 08:30",
    "⏰ 09:00",
    "⏰ 2026-10-19 09:00",
    "🔁 every 3 days",
    "🔁 monthly when done",
    "🔁 every month on the 2nd",
    "✅ 2026-10-01",
    "#tag",
    "[[Note]]",
    "é",
    "\u{a0}",
    "x",
];

fn any_line() -> impl Strategy<Value = String> {
    let prefix = prop::sample::select(&["- [ ] ", "* [x] ", "> 2) [X]\t", "\t- [ ]  "][..]);
    let pieces = prop::collection::vec(prop::sample::select(PIECES), 0..8);
    let block_id = prop::sample::select(&["", " ^id"][..]);
    (prefix, pieces, block_id)
        .prop_map(|(prefix, pieces, block_id)| format!("{prefix}T {}{block_id}", pieces.concat()))
        .prop_filter("one token of each kind", |line| {
            has_one_token_of_each_kind(line)
        })
}

fn any_date() -> impl Strategy<Value = Date> {
    (1_i64..3_000_000).prop_map(|days| date("0001-01-01").add_days(days).expect("a date"))
}

fn any_repeat() -> impl Strategy<Value = Repeat> {
    let unit = prop::sample::select(
        &[
            RepeatUnit::Day,
            RepeatUnit::Week,
            RepeatUnit::Month,
            RepeatUnit::Year,
        ][..],
    );
    let day = prop::option::of(1_u8..=31);
    (unit, 1_u32..40, day, any::<bool>()).prop_map(|(unit, interval, day, when_done)| Repeat {
        unit,
        interval,
        day_of_month: day.filter(|_| unit == RepeatUnit::Month),
        when_done,
    })
}

fn any_fields() -> impl Strategy<Value = TaskFields> {
    let time = || {
        (0_u8..24, 0_u8..60)
            .prop_map(|(hour, minute)| ClockTime::new(hour, minute).expect("a time"))
    };
    let reminder =
        (prop::option::of(any_date()), time()).prop_map(|(date, time)| Reminder { date, time });
    (
        prop::sample::select(&["T", "new title", "T a"][..]),
        prop::option::of((any_date(), prop::option::of(time()))),
        prop::option::of(reminder),
        prop::option::of(any_repeat()),
        prop::option::of(any_date()),
    )
        .prop_map(|(title, due, reminder, repeat, done)| {
            let (due, time) = due.map_or((None, None), |(due, time)| (Some(due), time));
            let reminder = reminder.filter(|reminder| due.is_some() || reminder.date.is_some());
            let reminder = reminder.map(|reminder| Reminder {
                date: reminder.date.filter(|date| Some(*date) != due),
                ..reminder
            });
            TaskFields {
                title: title.to_owned(),
                due,
                time,
                reminder,
                repeat,
                done,
            }
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn a_patched_task_reads_back(line in any_line(), checked in any::<bool>(), new in any_fields()) {
        let source = format!("Before\n\n{line}\n\nAfter");
        let (_, old) = fields(&line).expect("a task");
        let mut new = new;
        if new.title == "T" {
            new.title = old.title;
        }
        let patch = patch_task(&source, 8, checked, &new).expect("a task");
        let result = patch.apply(&source);
        let changed = result.strip_prefix("Before\n\n").and_then(|rest| rest.strip_suffix("\n\nAfter"));
        let changed = changed.expect("the other lines stay");
        if !checked {
            new.done = None;
        }
        let (now_checked, read) = fields(changed).expect("still a task");
        prop_assert_eq!(now_checked, checked);
        prop_assert_eq!(read, new, "in {:?} from {:?}", changed, line);
        prop_assert_eq!(changed.ends_with(" ^id"), line.ends_with(" ^id"));
    }
}
