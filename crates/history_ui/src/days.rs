use std::time::SystemTime;

use jiff::{ToSpan, Zoned, civil::Date, tz::TimeZone};

/// A moment in the time zone of this computer.
pub fn local(time: SystemTime) -> Zoned {
    Zoned::try_from(time)
        .unwrap_or_default()
        .with_time_zone(TimeZone::system())
}

/// "Today", "Yesterday", or the date for what is older.
pub fn day_name(day: Date, today: Date) -> String {
    if day == today {
        return "Today".to_owned();
    }
    if day.checked_add(1.day()).ok() == Some(today) {
        return "Yesterday".to_owned();
    }
    let format = match day.year() == today.year() {
        true => "%b %-d",
        false => "%b %-d, %Y",
    };
    day.strftime(format).to_string()
}
