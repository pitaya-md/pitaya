use std::sync::Arc;

use jiff::{Zoned, civil, tz::TimeZone};
use markdown::{ClockTime, Date, Repeat};
use notes_index::{INBOX, Schedule};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use settings::{SettingsFile, TasksSettings, VaultSettings};
use tasks::{
    About, DatedTasks, Plan, QuickAddText, REMINDER_ACTIONS, RemindMe, ScheduleField, TaskChange,
    TaskForm, TaskItem, TaskLists, TaskMark, describe_reminder, describe_repeat, relative_day,
    reminder_answer, tasks_in, with_task,
};

use crate::{CoreError, OpenVault, Problem, error::json, open_vault::parse};

/// A task as a row shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskRow {
    /// Stays the same while the task keeps its title.
    id: String,
    path: String,
    /// Counts from zero, from the start of the file.
    line: usize,
    /// The whole line.
    source: String,
    title: String,
    is_done: bool,
    is_late: bool,
    day: Option<String>,
    time: Option<String>,
    repeat: Option<String>,
    reminder: Option<String>,
    /// The name of its note.
    place: String,
}

#[derive(Serialize)]
struct Section {
    title: String,
    tasks: Vec<TaskRow>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Lists {
    /// What is late, due and completed today.
    today: Vec<Section>,
    /// A section for each day.
    upcoming: Vec<Section>,
    undated: Vec<Section>,
    /// How many are late or due today.
    due_count: usize,
}

/// `none`, `morning`, or how many minutes before, such as `15`. `custom` was written by hand.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct Remind(String);

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Answer {
    Due(Option<String>),
    Time(Option<String>),
    /// Such as `every 3 days`.
    Repeat(Option<String>),
    Remind(Remind),
}

/// What a form about a task shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Form {
    title: String,
    /// Whether the text of a new task says when.
    says_when: bool,
    due: Option<String>,
    day: Option<String>,
    time: Option<String>,
    /// In the words of [`Answer::Repeat`].
    repeat: Option<String>,
    repeat_label: Option<String>,
    remind: Remind,
    remind_label: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Change {
    /// Completes the task, or opens it again.
    Toggle,
    /// What a form has.
    Save {
        title: String,
        is_done: bool,
        answers: Vec<Answer>,
    },
    Delete,
    /// Puts back the line from before a change.
    Undo(String),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Changed {
    text: String,
    line: usize,
    source: String,
    before: String,
    /// When a task that repeats comes again.
    next_day: Option<String>,
}

#[derive(Serialize)]
struct Reminder {
    /// Names the task and what the message says, for [`answer_reminder`].
    id: String,
    /// On the clock of the phone, such as `2026-10-05T09:30:00`.
    at: civil::DateTime,
    title: String,
    body: String,
    /// The note of the task. `None` for the digest of a day.
    path: Option<String>,
}

#[derive(Serialize)]
struct Action {
    id: &'static str,
    label: &'static str,
}

impl Remind {
    fn of(schedule: &Schedule, morning: ClockTime) -> Self {
        Self(match (schedule.reminder, RemindMe::of(schedule, morning)) {
            (None, _) => "none".to_owned(),
            (_, None) => "custom".to_owned(),
            (_, Some(RemindMe::MorningOf)) => "morning".to_owned(),
            (_, Some(RemindMe::MinutesBefore(minutes))) => minutes.to_string(),
        })
    }

    fn choice(&self) -> Result<Option<RemindMe>, CoreError> {
        match self.0.as_str() {
            "none" => Ok(None),
            "morning" => Ok(Some(RemindMe::MorningOf)),
            minutes => {
                let minutes = minutes.parse().map_err(|_| not_a("reminder", &self.0))?;
                Ok(Some(RemindMe::MinutesBefore(minutes)))
            }
        }
    }
}

impl Answer {
    fn field(self, today: Date) -> Result<ScheduleField, CoreError> {
        Ok(match self {
            Self::Due(due) => ScheduleField::Due(due.as_deref().map(date).transpose()?),
            Self::Time(time) => ScheduleField::Time(time.as_deref().map(clock_time).transpose()?),
            Self::Repeat(repeat) => {
                let repeat = repeat.map(|repeat| repetition(&repeat, today));
                ScheduleField::Repeat(repeat.transpose()?)
            }
            Self::Remind(remind) => ScheduleField::Remind(remind.choice()?),
        })
    }
}

fn not_a(what: &str, text: &str) -> CoreError {
    CoreError::Failed {
        problem: Problem::Other,
        reason: format!("“{text}” is not a {what}"),
    }
}

fn read<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, CoreError> {
    serde_json::from_str(text).map_err(|error| CoreError::new(Problem::Other, &error))
}

fn date(text: &str) -> Result<Date, CoreError> {
    Date::parse(text).ok_or_else(|| not_a("date", text))
}

fn clock_time(text: &str) -> Result<ClockTime, CoreError> {
    QuickAddText::read_time(text).ok_or_else(|| not_a("time", text))
}

fn repetition(text: &str, today: Date) -> Result<Repeat, CoreError> {
    let read = QuickAddText::read(text, today);
    read.repeat.ok_or_else(|| not_a("repetition", text))
}

fn read_settings(text: &str) -> Result<TasksSettings, CoreError> {
    let stored = Map::from_iter([("tasks".to_owned(), read::<Value>(text)?)]);
    Ok(VaultSettings::read(&stored).tasks)
}

fn read_form(answers: Vec<Answer>, today: Date) -> Result<TaskForm, CoreError> {
    let mut form = TaskForm::default();
    for answer in answers {
        form.pick(answer.field(today)?);
    }
    Ok(form)
}

/// The clock of the phone, without where in the world it is.
fn read_now(now: &str) -> Result<Zoned, CoreError> {
    let at: civil::DateTime = now.parse().map_err(|_| not_a("time", now))?;
    at.to_zoned(TimeZone::UTC)
        .map_err(|error| CoreError::new(Problem::Other, &error))
}

/// Only the line tells which task of its note it is, so the name of the note does not matter.
fn known_task(line: u32, source: &str) -> Result<TaskItem, CoreError> {
    let mut found = tasks_in(&parse(INBOX)?, source).into_iter();
    let mut task = found.next().ok_or_else(|| not_a("task", source))?;
    task.line = line as usize;
    Ok(task)
}

fn row(task: &TaskItem, today: Date) -> TaskRow {
    let schedule = &task.schedule;
    TaskRow {
        id: format!("{}::{}::{}", task.key.note, task.title(), task.key.copy),
        path: task.key.note.as_str().to_owned(),
        line: task.line,
        source: task.source.to_string(),
        title: task.title().to_owned(),
        is_done: task.is_done,
        is_late: task.is_late(today),
        day: schedule.due.map(|due| relative_day(due, today)),
        time: schedule.time.map(|time| time.to_string()),
        repeat: schedule.repeat.as_ref().map(describe_repeat),
        reminder: schedule
            .reminder
            .map(|reminder| describe_reminder(&reminder, today)),
        place: task.source_name().to_owned(),
    }
}

/// Dates are `2026-10-05` and times are `09:30`. What has many parts goes in and out as JSON, in the
/// shapes of `src/platform/tasks.ts`. `settings` is the part of `app.json` about tasks.
#[uniffi::export]
impl OpenVault {
    /// The tasks with a title, as the phone groups them.
    pub fn task_lists(&self, today: &str) -> Result<String, CoreError> {
        let today = date(today)?;
        let lists = TaskLists::read(&self.notes()?, today);
        let rows = |tasks: &[TaskItem]| -> Vec<_> {
            let titled = tasks.iter().filter(|task| !task.title().is_empty());
            titled.map(|task| row(task, today)).collect()
        };
        let section = |title: &str, tasks: &[TaskItem]| Section {
            title: title.to_owned(),
            tasks: rows(tasks),
        };
        let filled = |sections: Vec<Section>| -> Vec<_> {
            let sections = sections.into_iter();
            sections
                .filter(|section| !section.tasks.is_empty())
                .collect()
        };
        let days = lists
            .upcoming
            .chunk_by(|left, right| left.schedule.due == right.schedule.due);
        let days = days.filter_map(|tasks| {
            let due = tasks.first()?.schedule.due?;
            Some(section(&relative_day(due, today), tasks))
        });
        let today_sections = vec![
            section("Overdue", &lists.overdue),
            section("Today", &lists.today),
            section("Completed", &lists.completed_today),
        ];
        let due_count = today_sections[..2].iter().map(|it| it.tasks.len()).sum();
        json(&Lists {
            due_count,
            today: filled(today_sections),
            upcoming: filled(days.collect()),
            undated: filled(vec![section("No date", &lists.undated)]),
        })
    }

    /// The messages that come next, and those of the last hours.
    pub fn plan_reminders(&self, now: &str, settings: &str) -> Result<String, CoreError> {
        let tasks = DatedTasks::read(&self.notes()?);
        let plan = Plan::new(&tasks, &read_settings(settings)?, &read_now(now)?);
        let reminders = plan.messages.into_iter().map(|message| {
            Ok(Reminder {
                id: json(&message.about)?,
                at: message.at(),
                path: match &message.about {
                    About::Task(mark) => Some(mark.note.as_str().to_owned()),
                    About::Digest(_) => None,
                },
                title: message.title,
                body: message.body,
            })
        });
        json(&reminders.collect::<Result<Vec<_>, CoreError>>()?)
    }
}

/// What a form shows after these answers. `source` is the line of a task that is there, and `text`
/// is what the person typed.
#[uniffi::export]
pub fn read_task_form(
    source: Option<String>,
    text: &str,
    answers: &str,
    today: &str,
    settings: &str,
) -> Result<String, CoreError> {
    let (today, settings) = (date(today)?, read_settings(settings)?);
    let form = read_form(read(answers)?, today)?;
    let (typed, schedule) = match source {
        Some(source) => {
            let task = known_task(0, &source)?;
            let typed = QuickAddText {
                title: text.trim().to_owned(),
                ..QuickAddText::default()
            };
            (typed, form.change(today, &settings).apply(task.schedule))
        }
        None => {
            let typed = QuickAddText::read(text, today);
            let schedule = form.new_schedule(&typed, today, &settings);
            (typed, schedule)
        }
    };
    let choice = RemindMe::of(&schedule, settings.untimed_reminder);
    json(&Form {
        title: typed.title,
        says_when: !typed.found.is_empty(),
        due: schedule.due.map(|due| due.to_string()),
        day: schedule.due.map(|due| relative_day(due, today)),
        time: schedule.time.map(|time| time.to_string()),
        repeat_label: schedule.repeat.as_ref().map(describe_repeat),
        repeat: schedule.repeat.map(|repeat| repeat.to_string()),
        remind: Remind::of(&schedule, settings.untimed_reminder),
        remind_label: schedule.reminder.map(|reminder| {
            choice.map_or_else(|| describe_reminder(&reminder, today), RemindMe::label)
        }),
    })
}

/// The text of a note after a change of one of its tasks. `None` when the task is gone or is
/// another one by now.
#[uniffi::export]
pub fn change_task(
    text: &str,
    line: u32,
    source: &str,
    change: &str,
    today: &str,
    settings: &str,
) -> Result<Option<String>, CoreError> {
    let (today, settings) = (date(today)?, read_settings(settings)?);
    let task = known_task(line, source)?;
    let changes = match read(change)? {
        Change::Toggle => vec![TaskChange::Toggle(today)],
        Change::Delete => vec![TaskChange::Restore("".into())],
        Change::Undo(before) => vec![TaskChange::Restore(before.into())],
        Change::Save {
            title,
            is_done,
            answers,
        } => {
            let schedule = read_form(answers, today)?.change(today, &settings);
            let save = TaskChange::Set { title, schedule };
            let toggle = (is_done != task.is_done).then_some(TaskChange::Toggle(today));
            std::iter::once(save).chain(toggle).collect()
        }
    };
    let (mut written, mut seen, mut before) = (text.to_owned(), task, None);
    let mut next_due = None;
    for change in changes {
        let Some((patch, Some(edit))) = change.plan(&written, &seen) else {
            return Ok(None);
        };
        written = patch.apply(&written);
        before.get_or_insert(edit.before);
        next_due = edit.next_due;
        // The next change has to see the dates of the new line.
        seen = tasks_in(&edit.task.key.note, &edit.task.source)
            .into_iter()
            .next()
            .map_or_else(
                || edit.task.clone(),
                |task| TaskItem {
                    line: edit.task.line,
                    ..task
                },
            );
    }
    let changed = Changed {
        text: written,
        line: seen.line,
        source: seen.source.to_string(),
        before: before.map_or_else(String::new, |line: Arc<str>| line.to_string()),
        next_day: next_due.map(|due| relative_day(due, today)),
    };
    json(&changed).map(Some)
}

/// The inbox with one more task at its end. `None` when the text names no task.
#[uniffi::export]
pub fn add_task(
    inbox: &str,
    text: &str,
    answers: &str,
    today: &str,
    settings: &str,
) -> Result<Option<String>, CoreError> {
    let (today, settings) = (date(today)?, read_settings(settings)?);
    let typed = QuickAddText::read(text, today);
    let schedule = read_form(read(answers)?, today)?.new_schedule(&typed, today, &settings);
    Ok((!typed.title.is_empty()).then(|| with_task(inbox, &typed.title, &schedule)))
}

/// The buttons of a message about a task.
#[uniffi::export]
pub fn reminder_actions() -> Result<String, CoreError> {
    let actions = REMINDER_ACTIONS.map(|(id, label)| Action {
        id,
        label: label.as_str(),
    });
    json(&actions)
}

/// The text of the note after a button of a message. `None` when the task is not as the message
/// said anymore.
#[uniffi::export]
pub fn answer_reminder(
    text: &str,
    reminder: &str,
    action: &str,
    now: &str,
    settings: &str,
) -> Result<Option<String>, CoreError> {
    let About::Task(mark) = read(reminder)? else {
        return Ok(None);
    };
    let change = reminder_answer(action, &read_now(now)?, &read_settings(settings)?);
    let mut tasks = tasks_in(&mark.note, text).into_iter();
    let task = tasks.find(|task| !task.is_done && TaskMark::of(task) == mark);
    let planned = change
        .zip(task)
        .and_then(|(change, task)| change.plan(text, &task));
    Ok(planned.and_then(|(patch, edit)| edit.map(|_| patch.apply(text))))
}

#[cfg(test)]
mod tests {
    use std::fs;

    use pretty_assertions::assert_eq;
    use serde_json::json as value;

    use super::*;

    const TODAY: &str = "2026-10-05";
    const SETTINGS: &str = r#"{"quietHoursEnabled": false, "digestEnabled": false}"#;

    fn parsed(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    fn change(text: &str, task: &Value, change: &Value) -> Option<Value> {
        let line = task["line"].as_u64().unwrap() as u32;
        let source = task["source"].as_str().unwrap();
        let change = change.to_string();
        let changed = change_task(text, line, source, &change, TODAY, SETTINGS);
        changed.unwrap().map(|changed| parsed(&changed))
    }

    #[test]
    fn groups_the_tasks_that_the_files_have_now() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join(".pitaya")).unwrap();
        let note = "# Week\n- [ ] Pack 📅 2026-10-05 09:30 🔁 every week\n- [ ] Pay 📅 2026-10-01\n\
                    - [ ] Call 📅 2026-10-06\n- [x] Old ✅ 2026-09-01\n";
        fs::write(folder.path().join("Week.md"), note).unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let lists = || parsed(&vault.task_lists(TODAY).unwrap());
        let shown = lists();
        assert_eq!(shown["dueCount"], 2);
        assert_eq!(shown["today"][0]["tasks"][0]["day"], "Thu, Oct 1");
        assert_eq!(
            shown["today"][1]["tasks"][0],
            value!({
                "id": "Week.md::Pack::0", "path": "Week.md", "line": 1,
                "source": "- [ ] Pack 📅 2026-10-05 09:30 🔁 every week",
                "title": "Pack", "isDone": false, "isLate": false, "day": "Today",
                "time": "09:30", "repeat": "Weekly", "reminder": null, "place": "Week",
            })
        );
        assert_eq!(shown["upcoming"][0]["title"], "Tomorrow");

        let inbox = add_task("", "Buy milk", "[]", TODAY, SETTINGS).unwrap();
        vault.write_text(INBOX, &inbox.unwrap(), false).unwrap();
        vault.write_text("Week.md", "", false).unwrap();
        let shown = lists();
        assert_eq!(shown["dueCount"], 0);
        assert_eq!(shown["undated"][0]["tasks"][0]["place"], "Inbox");
    }

    #[test]
    fn a_change_finds_its_task_again_and_can_be_undone() {
        let text = "- [ ] Pack 📅 2026-10-01 🔁 every week\r\n- [ ] Pay 📅 2026-10-05\r\n";
        let pack = value!({"line": 7, "source": "- [ ] Pack 📅 2026-10-01 🔁 every week"});
        let done = change(text, &pack, &value!("toggle")).unwrap();
        assert_eq!(
            done["text"],
            "- [ ] Pack 📅 2026-10-08 🔁 every week\r\n- [ ] Pay 📅 2026-10-05\r\n"
        );
        assert_eq!(done["nextDay"], "Thu");
        let undone = value!({"undo": done["before"]});
        let undone = change(done["text"].as_str().unwrap(), &done, &undone).unwrap();
        assert_eq!(undone["text"], text);

        let pay = value!({"line": 1, "source": "- [ ] Pay 📅 2026-10-05"});
        let save = value!({"save": {"title": "Pay rent", "isDone": true, "answers": [
            {"time": "14:00"}, {"remind": "15"}
        ]}});
        let saved = change(text, &pay, &save).unwrap();
        assert_eq!(
            saved["source"],
            "- [x] Pay rent 📅 2026-10-05 14:00 ⏰ 13:45 ✅ 2026-10-05"
        );
        assert_eq!(saved["before"], "- [ ] Pay 📅 2026-10-05");
        let other = "- [ ] Pay someone else\n";
        assert_eq!(change(other, &pay, &value!("delete")), None);
        let closed = "- [x] Pay 📅 2026-10-05 ✅ 2026-10-05\n";
        assert_eq!(change(closed, &pay, &value!("toggle")), None);
    }

    #[test]
    fn a_form_shows_what_the_text_and_the_answers_say() {
        let form = |text: &str, answers: Value| {
            let answers = answers.to_string();
            parsed(&read_task_form(None, text, &answers, TODAY, SETTINGS).unwrap())
        };
        let typed = form("Call Ana tomorrow at 3pm", value!([]));
        assert_eq!(typed["title"], "Call Ana");
        assert_eq!(
            (&typed["day"], &typed["time"]),
            (&value!("Tomorrow"), &value!("15:00"))
        );
        assert_eq!(
            (&typed["remind"], &typed["remindLabel"]),
            (&value!("0"), &value!("At time"))
        );
        let answered = form("Call Ana tomorrow at 3pm", value!([{"due": null}]));
        assert_eq!(
            (&answered["time"], &answered["remind"]),
            (&Value::Null, &value!("none"))
        );
    }

    #[test]
    fn a_reminder_is_answered_only_while_its_task_says_the_same() {
        let folder = tempfile::tempdir().unwrap();
        let text = "- [ ] Pay 📅 2026-10-05 14:00 ⏰ 13:45\n";
        fs::write(folder.path().join("Week.md"), text).unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let now = "2026-10-05T12:00:00";
        let plan = parsed(&vault.plan_reminders(now, SETTINGS).unwrap());
        assert_eq!(plan[0]["at"], "2026-10-05T13:45:00");
        assert_eq!(plan[0]["path"], "Week.md");
        let id = plan[0]["id"].as_str().unwrap();
        let answer = |text: &str, action: &str| {
            answer_reminder(text, id, action, "2026-10-05T13:50:00", SETTINGS).unwrap()
        };
        assert_eq!(
            answer(text, "snooze-10m").unwrap(),
            "- [ ] Pay 📅 2026-10-05 14:00 ⏰ 14:00\n"
        );
        assert!(answer(text, "done").unwrap().starts_with("- [x] Pay"));
        assert_eq!(
            answer("- [ ] Pay 📅 2026-10-06 14:00 ⏰ 13:45\n", "done"),
            None
        );
    }
}
