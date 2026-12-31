use std::fmt;

use jiff::tz::TimeZone;
use markdown::{Date, Value};

use crate::{kind::is_date, text::trim};

/// A day as the note writes it. The digits may name a day that no month has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct IsoDay {
    year: u16,
    month: u8,
    day: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CalendarDay {
    pub date: Date,
    /// False for the days of the months before and after that fill the first and last week.
    pub in_month: bool,
}

impl IsoDay {
    /// Reads a day, or the local day of a time such as `2026-10-11T12:00:00Z`.
    pub(super) fn read(value: &Value, time_zone: &TimeZone) -> Option<Self> {
        let Value::String(text) = value else {
            return None;
        };
        Self::parse(text, time_zone)
    }

    pub(super) fn parse(text: &str, time_zone: &TimeZone) -> Option<Self> {
        let text = trim(text);
        let day = text.get(..10).filter(|day| is_date(day))?;
        if text[10..].starts_with('T')
            && let Ok(time) = text.parse::<jiff::Timestamp>()
        {
            let local = time.to_zoned(time_zone.clone()).date();
            return Some(Self {
                year: local.year().unsigned_abs(),
                month: local.month().unsigned_abs(),
                day: local.day().unsigned_abs(),
            });
        }
        let number = |digits: &str| {
            digits
                .bytes()
                .fold(0_u16, |number, digit| number * 10 + u16::from(digit - b'0'))
        };
        Some(Self {
            year: number(&day[..4]),
            month: number(&day[5..7]) as u8,
            day: number(&day[8..]) as u8,
        })
    }

    /// The text of a time on another local day, such as `2026-10-12T12:00:00Z`. Nothing when the
    /// value is only a day.
    pub(super) fn time_on(value: &Value, day: Date, time_zone: &TimeZone) -> Option<String> {
        let Value::String(text) = value else {
            return None;
        };
        let (written, time) = trim(text).split_at_checked(10)?;
        let from = Self::parse(text, time_zone)?.date()?;
        let written = Date::parse(written).filter(|_| time.starts_with('T'))?;
        let moved = written.add_days(from.days_until(day))?;
        Some(format!("{moved}{time}"))
    }

    pub fn date(self) -> Option<Date> {
        Date::new(self.year, self.month, self.day)
    }
}

impl From<Date> for IsoDay {
    fn from(date: Date) -> Self {
        Self {
            year: date.year(),
            month: date.month(),
            day: date.day(),
        }
    }
}

impl fmt::Display for IsoDay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// The whole weeks that show a month. `first_weekday` counts from Monday.
pub fn month_grid(year: u16, month: u8, first_weekday: u8) -> Vec<CalendarDay> {
    let Some(first) = Date::new(year, month, 1) else {
        return Vec::new();
    };
    let days = first
        .add_months(0, 31)
        .map_or(31, |last| i64::from(last.day()));
    let offset = i64::from((first.weekday() + 7 - first_weekday % 7) % 7);
    let cells = (offset + days + 6) / 7 * 7;
    (-offset..cells - offset)
        .filter_map(|day| {
            Some(CalendarDay {
                date: first.add_days(day)?,
                in_month: (0..days).contains(&day),
            })
        })
        .collect()
}
