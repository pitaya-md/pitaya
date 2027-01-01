use markdown::{ClockTime, Date, Reminder, Repeat, RepeatUnit};
use notes_index::Schedule;
use settings::DefaultReminder;

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const MINUTES_OF_DAY: i64 = 24 * 60;

fn weekday_name(date: Date) -> &'static str {
    WEEKDAYS[usize::from(date.weekday()) % WEEKDAYS.len()]
}

/// "Tomorrow", "Fri" in the next days, and "Tue, Jan 5" for all others.
pub fn relative_day(date: Date, today: Date) -> String {
    match today.days_until(date) {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        2..=6 => weekday_name(date).to_owned(),
        _ => {
            let month = MONTHS[(usize::from(date.month()) + 11) % MONTHS.len()];
            let day = format!("{}, {month} {}", weekday_name(date), date.day());
            match date.year() == today.year() {
                true => day,
                false => format!("{day}, {}", date.year()),
            }
        }
    }
}

pub fn describe_repeat(repeat: &Repeat) -> String {
    if repeat.interval <= 1 && repeat.day_of_month.is_none() && !repeat.when_done {
        let name = match repeat.unit {
            RepeatUnit::Day => "Daily",
            RepeatUnit::Week => "Weekly",
            RepeatUnit::Month => "Monthly",
            RepeatUnit::Year => "Yearly",
        };
        return name.to_owned();
    }
    repeat.to_string().replacen("every", "Every", 1)
}

/// Such as "Tomorrow 09:30", or only the time when it is on the day of the task.
pub fn describe_reminder(reminder: &Reminder, today: Date) -> String {
    let day = reminder.date.map(|date| relative_day(date, today));
    let day = day.map_or_else(String::new, |day| format!("{day} "));
    format!("{day}{}", reminder.time)
}

/// When a task reminds, as the user chooses it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemindMe {
    MinutesBefore(u16),
    /// At the time for tasks that have none.
    MorningOf,
}

impl From<DefaultReminder> for RemindMe {
    fn from(reminder: DefaultReminder) -> Self {
        Self::MinutesBefore(match reminder {
            DefaultReminder::AtTime => 0,
            DefaultReminder::FiveMinutes => 5,
            DefaultReminder::FifteenMinutes => 15,
            DefaultReminder::OneHour => 60,
        })
    }
}

impl RemindMe {
    pub fn label(self) -> String {
        match self {
            Self::MinutesBefore(0) => "At time".to_owned(),
            Self::MinutesBefore(60) => "1 hour before".to_owned(),
            Self::MinutesBefore(minutes) => format!("{minutes} min before"),
            Self::MorningOf => "Morning of".to_owned(),
        }
    }

    pub fn reminder(self, due: Date, time: Option<ClockTime>, morning: ClockTime) -> Reminder {
        let (Self::MinutesBefore(minutes), Some(time)) = (self, time) else {
            return Reminder {
                date: None,
                time: morning,
            };
        };
        let at = minute_of_day(time) - i64::from(minutes);
        let date = due.add_days(at.div_euclid(MINUTES_OF_DAY));
        Reminder {
            date: date.filter(|date| *date != due),
            time: clock_time(at.rem_euclid(MINUTES_OF_DAY)).unwrap_or(time),
        }
    }

    /// Which choice gave the reminder of a task. `None` for one that was written by hand.
    pub fn of(schedule: &Schedule, morning: ClockTime) -> Option<Self> {
        let (reminder, due) = (schedule.reminder?, schedule.due?);
        let is_morning = reminder.date.is_none() && reminder.time == morning;
        let Some(time) = schedule.time else {
            return is_morning.then_some(Self::MorningOf);
        };
        let days = reminder.date.map_or(0, |date| date.days_until(due));
        let before = days * MINUTES_OF_DAY + minute_of_day(time) - minute_of_day(reminder.time);
        match u16::try_from(before) {
            Ok(minutes @ (0 | 5 | 15 | 60)) => Some(Self::MinutesBefore(minutes)),
            _ => is_morning.then_some(Self::MorningOf),
        }
    }
}

/// One answer about when a task is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScheduleField {
    Due(Option<Date>),
    Time(Option<ClockTime>),
    Repeat(Option<Repeat>),
    Remind(Option<RemindMe>),
}

/// What the user answered, one after the other.
#[derive(Clone, Debug)]
pub struct ScheduleChange {
    pub fields: Vec<ScheduleField>,
    /// The day for a task that needs one and has none.
    pub today: Date,
    /// When a task without a time reminds.
    pub morning: ClockTime,
}

impl ScheduleChange {
    /// A reminder that was chosen as "15 min before" stays that when the day or the time changes,
    /// and one on a day of its own moves by as many days.
    pub fn apply(&self, old: Schedule) -> Schedule {
        let fields = self.fields.iter();
        fields.fold(old, |old, field| self.apply_one(*field, old))
    }

    fn apply_one(&self, field: ScheduleField, old: Schedule) -> Schedule {
        let choice = RemindMe::of(&old, self.morning);
        let mut new = old;
        match field {
            ScheduleField::Due(due) => new.due = due,
            ScheduleField::Time(time) => new.time = time,
            ScheduleField::Repeat(repeat) => new.repeat = repeat,
            ScheduleField::Remind(remind) => {
                let due = new.due.unwrap_or(self.today);
                new.reminder = remind.map(|remind| remind.reminder(due, new.time, self.morning));
            }
        }
        let needs_day = match field {
            ScheduleField::Due(_) => false,
            ScheduleField::Time(time) => time.is_some(),
            ScheduleField::Repeat(repeat) => repeat.is_some(),
            ScheduleField::Remind(remind) => remind.is_some(),
        };
        if needs_day {
            new.due = new.due.or(Some(self.today));
        }
        let moves = matches!(field, ScheduleField::Due(_) | ScheduleField::Time(_));
        if let (true, Some(due), Some(reminder)) = (moves, new.due, old.reminder) {
            new.reminder = Some(match (choice, old.due) {
                (Some(choice), _) => choice.reminder(due, new.time, self.morning),
                (None, Some(old_due)) => Reminder {
                    date: reminder
                        .date
                        .and_then(|date| date.add_days(old_due.days_until(due))),
                    ..reminder
                },
                (None, None) => reminder,
            });
        }
        new
    }
}

fn minute_of_day(time: ClockTime) -> i64 {
    i64::from(time.hour()) * 60 + i64::from(time.minute())
}

fn clock_time(minutes: i64) -> Option<ClockTime> {
    let part = |value: i64| u8::try_from(value).ok();
    ClockTime::new(part(minutes / 60)?, part(minutes % 60)?)
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn date(text: &str) -> Date {
        Date::parse(text).unwrap()
    }

    #[test]
    fn a_reminder_follows_its_task() {
        let morning = ClockTime::new(9, 0).unwrap();
        let time = |hour, minute| ClockTime::new(hour, minute).unwrap();
        let set = |field, old| {
            let today = date("2026-03-04");
            ScheduleChange {
                fields: vec![field],
                today,
                morning,
            }
            .apply(old)
        };
        let at = set(ScheduleField::Time(Some(time(14, 0))), Schedule::default());
        assert_eq!(at.due, Some(date("2026-03-04")));
        let before = Some(RemindMe::MinutesBefore(15));
        let reminds = set(ScheduleField::Remind(before), at);
        assert_eq!(reminds.reminder.unwrap().time, time(13, 45));
        let later = set(ScheduleField::Time(Some(time(16, 0))), reminds);
        assert_eq!(later.reminder.unwrap().time, time(15, 45));
        let untimed = set(ScheduleField::Time(None), later);
        assert_eq!(untimed.reminder.unwrap().time, morning);

        let by_hand = Schedule {
            due: Some(date("2026-03-10")),
            reminder: Some(Reminder {
                date: Some(date("2026-03-08")),
                time: time(18, 0),
            }),
            ..Schedule::default()
        };
        let moved = set(ScheduleField::Due(Some(date("2026-03-12"))), by_hand);
        assert_eq!(moved.reminder.unwrap().date, Some(date("2026-03-10")));
    }
}
