use std::time::{Duration, SystemTime};

use jiff::{Timestamp, ToSpan, tz::TimeZone};
use language::{short_date, short_date_with_year, tr};

/// When a note changed, as short as it can be said: "5 min ago", "yesterday", "Mar 4".
pub fn age(modified: SystemTime, now: Timestamp, zone: &TimeZone) -> String {
    let Ok(modified) = Timestamp::try_from(modified) else {
        return String::new();
    };
    let elapsed = Duration::try_from(now.duration_since(modified)).unwrap_or_default();
    let minutes = elapsed.as_secs() / 60;
    if minutes < 1 {
        return tr!("just now").to_string();
    }
    if minutes < 60 {
        return tr!("{minutes} min ago");
    }
    let day = modified.to_zoned(zone.clone()).date();
    let today = now.to_zoned(zone.clone()).date();
    if day == today {
        let hours = minutes / 60;
        return tr!(hours, one: "{hours} hour ago", other: "{hours} hours ago");
    }
    if today
        .checked_sub(1.day())
        .is_ok_and(|yesterday| yesterday == day)
    {
        return tr!("yesterday").to_string();
    }
    let (month, number) = (day.month().unsigned_abs(), day.day().unsigned_abs());
    match day.year() == today.year() {
        true => short_date(month, number),
        false => short_date_with_year(day.year(), month, number),
    }
}
