use std::time::SystemTime;

use jiff::{ToSpan, Zoned, civil::Date, tz::TimeZone};
use language::{short_date, short_date_with_year, tr};

/// A moment in the time zone of this computer.
pub fn local(time: SystemTime) -> Zoned {
    Zoned::try_from(time)
        .unwrap_or_default()
        .with_time_zone(TimeZone::system())
}

/// "Today", "Yesterday", or the date for what is older.
pub fn day_name(day: Date, today: Date) -> String {
    if day == today {
        return tr!("Today").to_string();
    }
    if is_yesterday(day, today) {
        return tr!("Yesterday").to_string();
    }
    let (month, number) = (day.month().unsigned_abs(), day.day().unsigned_abs());
    match day.year() == today.year() {
        true => short_date(month, number),
        false => short_date_with_year(day.year(), month, number),
    }
}

pub(crate) fn is_yesterday(day: Date, today: Date) -> bool {
    day.checked_add(1.day()).ok() == Some(today)
}
