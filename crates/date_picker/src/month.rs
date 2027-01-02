use jiff::Zoned;
use markdown::Date;

pub(crate) const DAYS_OF_WEEK: usize = 7;

/// The date where the user is. `None` when the clock of the computer is far off.
pub fn today() -> Option<Date> {
    let now = Zoned::now();
    let number = |value: i8| u8::try_from(value).ok();
    Date::new(
        u16::try_from(now.year()).ok()?,
        number(now.month())?,
        number(now.day())?,
    )
}

/// "December 25, 2026".
pub fn long_date(date: Date) -> String {
    language::long_date_with_year(date.year().cast_signed(), date.month(), date.day())
}

/// "Friday, December 25".
pub fn day_title(date: Date) -> String {
    let weekday = language::weekday(date.weekday() + 1);
    format!(
        "{weekday}, {}",
        language::long_date(date.month(), date.day())
    )
}

/// A month as a calendar shows it, in weeks that start on Monday.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    first: Date,
}

impl Month {
    /// The month that has this day.
    pub fn of(day: Date) -> Self {
        let first = Date::new(day.year(), day.month(), 1);
        Self {
            first: first.unwrap_or(day),
        }
    }

    /// The month so many months later, if the years 0 to 9999 have it.
    pub fn after(self, months: i64) -> Option<Self> {
        Some(Self {
            first: self.first.add_months(months, 1)?,
        })
    }

    /// "December 2026".
    pub fn title(self) -> String {
        format!(
            "{} {}",
            language::month(self.first.month()),
            self.first.year()
        )
    }

    pub fn has(self, day: Date) -> bool {
        (day.year(), day.month()) == (self.first.year(), self.first.month())
    }

    /// All days of the weeks that the month is in. Some of them are days of its neighbors.
    pub fn weeks(self) -> Vec<Vec<Date>> {
        let before = i64::from(self.first.weekday());
        let mut weeks = Vec::with_capacity(6);
        for start in (0..).step_by(DAYS_OF_WEEK) {
            let days = (start..).take(DAYS_OF_WEEK);
            let week: Vec<_> = days
                .filter_map(|day| self.first.add_days(day - before))
                .collect();
            if !week.iter().any(|day| self.has(*day)) {
                break;
            }
            weeks.push(week);
        }
        weeks
    }
}
