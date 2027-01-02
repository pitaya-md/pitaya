use jiff::{SignedDuration, Timestamp, ToSpan, Zoned, civil};
use language::{Text, tr};
use markdown::{ClockTime, Date, Reminder};
use notes_index::Schedule;
use serde::{Deserialize, Serialize};
use settings::TasksSettings;
use vault::VaultPath;

use crate::{change::TaskChange, dated_tasks::DatedTasks, task_lists::TaskItem};

/// A reminder that the app could not show is still shown this much later.
const LATEST: SignedDuration = SignedDuration::from_hours(6);

/// How many days after today the app knows its messages, for a vault that is not open.
const DAYS_AHEAD: i64 = 2;

/// Which task a message is about, and what it said, so that an answer to an old message does
/// nothing.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TaskMark {
    pub note: VaultPath,
    title: String,
    copy: usize,
    due: Option<String>,
    at: Option<civil::DateTime>,
}

impl TaskMark {
    pub fn of(task: &TaskItem) -> Self {
        Self {
            note: task.key.note.clone(),
            title: task.key.title.to_string(),
            copy: task.key.copy,
            due: task.schedule.due.map(|due| due.to_string()),
            at: reminds_at(&task.schedule),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum About {
    Task(TaskMark),
    /// How the day looks.
    Digest(civil::Date),
}

/// A message to the user, and when it comes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Message {
    at: civil::DateTime,
    pub about: About,
    pub title: String,
    pub body: String,
}

impl Message {
    /// On the clock of wherever the person is.
    pub fn at(&self) -> civil::DateTime {
        self.at
    }

    pub fn time(&self, now: &Zoned) -> Option<Timestamp> {
        let at = self.at.to_zoned(now.time_zone().clone()).ok()?;
        Some(at.timestamp())
    }

    /// Whether it still shows, when the app could not show it in time.
    pub fn is_due(&self, now: &Zoned) -> bool {
        let now_is = now.timestamp();
        self.time(now)
            .is_some_and(|at| now_is - LATEST < at && at <= now_is)
    }
}

/// The messages of a vault that come next.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub has_sound: bool,
    pub messages: Vec<Message>,
    /// It says nothing about messages from this day on.
    end: civil::Date,
}

fn civil_date(date: Date) -> Option<civil::Date> {
    let part = |value: u8| i8::try_from(value).ok();
    let year = i16::try_from(date.year()).ok()?;
    civil::Date::new(year, part(date.month())?, part(date.day())?).ok()
}

fn civil_time(time: ClockTime) -> Option<civil::Time> {
    let part = |value: u8| i8::try_from(value).ok();
    civil::Time::new(part(time.hour())?, part(time.minute())?, 0, 0).ok()
}

fn clock_time(time: civil::Time) -> Option<ClockTime> {
    let part = |value: i8| u8::try_from(value).ok();
    ClockTime::new(part(time.hour())?, part(time.minute())?)
}

pub fn date_of(day: civil::Date) -> Option<Date> {
    let part = |value: i8| u8::try_from(value).ok();
    let year = u16::try_from(day.year()).ok()?;
    Date::new(year, part(day.month())?, part(day.day())?)
}

/// When the line of a task asks for a reminder.
fn reminds_at(schedule: &Schedule) -> Option<civil::DateTime> {
    let reminder = schedule.reminder?;
    let date = civil_date(reminder.date.or(schedule.due)?)?;
    Some(date.to_datetime(civil_time(reminder.time)?))
}

/// Moves a time in the quiet hours to their end.
fn after_quiet_hours(at: civil::DateTime, settings: &TasksSettings) -> Option<civil::DateTime> {
    if !settings.is_quiet_at(clock_time(at.time())?) {
        return Some(at);
    }
    let end = civil_time(settings.quiet_hours_end)?;
    let day = match at.time() < end {
        true => at.date(),
        false => at.date().tomorrow().ok()?,
    };
    Some(day.to_datetime(end))
}

impl Plan {
    /// What comes, and what came so late that it can still show.
    pub fn new(tasks: &DatedTasks, settings: &TasksSettings, now: &Zoned) -> Self {
        let today = now.date();
        let end = today.saturating_add((DAYS_AHEAD + 1).days());
        let mut messages = reminders(&tasks.named, settings);
        if let Some(time) = civil_time(settings.digest_time).filter(|_| settings.digest) {
            // Quiet hours can move the digest to the next morning.
            let days = (-1..=DAYS_AHEAD).filter_map(|day| today.checked_add(day.days()).ok());
            messages.extend(days.filter_map(|day| {
                let at = after_quiet_hours(day.to_datetime(time), settings)?;
                Some(Message {
                    at,
                    about: About::Digest(at.date()),
                    title: tr!("Today in Pitaya").to_string(),
                    body: digest(tasks, date_of(at.date())?)?,
                })
            }));
        }
        let earliest = now.datetime().saturating_sub(LATEST);
        messages.retain(|message| earliest <= message.at && message.at.date() < end);
        Self {
            has_sound: settings.sound,
            messages,
            end,
        }
    }

    /// Whether a message is not in the plan, although its day is.
    pub fn lacks(&self, message: &Message) -> bool {
        message.at.date() < self.end
            && !self
                .messages
                .iter()
                .any(|known| known.about == message.about)
    }

    /// The part that is still to come.
    pub fn after(&self, now: &Zoned) -> Self {
        let messages = self.messages.iter();
        let next = messages.filter(|message| {
            let at = message.time(now);
            at.is_some_and(|at| at > now.timestamp())
        });
        Self {
            messages: next.cloned().collect(),
            ..self.clone()
        }
    }

    /// Takes in the tasks that a note has now.
    pub fn change_note(&mut self, note: &VaultPath, tasks: &[TaskItem], settings: &TasksSettings) {
        self.messages
            .retain(|message| !matches!(&message.about, About::Task(mark) if mark.note == *note));
        let mut added = reminders(tasks, settings);
        added.retain(|message| message.at.date() < self.end);
        self.messages.extend(added);
    }
}

fn reminders(tasks: &[TaskItem], settings: &TasksSettings) -> Vec<Message> {
    if !settings.reminders {
        return Vec::new();
    }
    let open = tasks.iter().filter(|task| !task.is_done);
    let messages = open.filter_map(|task| {
        let source = task.source_name();
        Some(Message {
            at: after_quiet_hours(reminds_at(&task.schedule)?, settings)?,
            about: About::Task(TaskMark::of(task)),
            title: task.title().to_string(),
            body: match task.schedule.time {
                Some(time) => tr!("Due {time} · {source}"),
                None => source.to_string(),
            },
        })
    });
    messages.collect()
}

/// Such as "2 tasks today, 1 overdue. First up: Call Ana at 10:00."
fn digest(tasks: &DatedTasks, today: Date) -> Option<String> {
    let late = tasks.due_days().filter(|due| *due < today).count();
    let count = tasks.due_days().filter(|due| *due == today).count();
    if count + late == 0 {
        return None;
    }
    let today_text = tr!(count, one: "{count} task today", other: "{count} tasks today");
    let text = match late {
        0 => format!("{today_text}."),
        _ => tr!("{today}, {late} overdue.", today = today_text),
    };
    let named = tasks.named.iter();
    let due = named.filter(|task| task.schedule.due == Some(today));
    let timed = due.filter_map(|task| Some((task.schedule.time?, task)));
    Some(match timed.min_by_key(|(time, _)| *time) {
        Some((time, first)) => {
            let first = tr!("First up: {title} at {time}.", title = first.title());
            format!("{text} {first}")
        }
        None => text,
    })
}

/// How long the user puts a task off, from its notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Snooze {
    Minutes(i64),
    TomorrowMorning,
}

impl Snooze {
    fn reminder(self, now: &Zoned, morning: ClockTime) -> Option<Reminder> {
        let (at, time) = match self {
            Self::Minutes(minutes) => {
                let at = now.checked_add(minutes.minutes()).ok()?;
                let part = |value: i8| u8::try_from(value).ok();
                let time = ClockTime::new(part(at.hour())?, part(at.minute())?)?;
                (at, time)
            }
            Self::TomorrowMorning => (now.tomorrow().ok()?, morning),
        };
        Some(Reminder {
            date: Some(date_of(at.date())?),
            time,
        })
    }
}

const DONE: &str = "done";

/// The buttons of a message about a task, and what they say.
pub const REMINDER_ACTIONS: [(&str, Text); 4] = [
    (DONE, tr!("Mark Done")),
    ("snooze-10m", tr!("Snooze 10 Minutes")),
    ("snooze-1h", tr!("Snooze 1 Hour")),
    ("snooze-tomorrow", tr!("Tomorrow Morning")),
];

/// What a button of [`REMINDER_ACTIONS`] changes.
pub fn reminder_answer(action: &str, now: &Zoned, settings: &TasksSettings) -> Option<TaskChange> {
    let snooze = match action {
        DONE => return date_of(now.date()).map(TaskChange::Toggle),
        "snooze-10m" => Snooze::Minutes(10),
        "snooze-1h" => Snooze::Minutes(60),
        "snooze-tomorrow" => Snooze::TomorrowMorning,
        _ => return None,
    };
    let reminder = snooze.reminder(now, settings.untimed_reminder);
    reminder.map(TaskChange::Snooze)
}
