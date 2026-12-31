use std::time::{Duration, SystemTime};

use jiff::{Timestamp, ToSpan, tz::TimeZone};

/// When a note changed, as short as it can be said: "5 min ago", "yesterday", "Mar 4".
pub fn age(modified: SystemTime, now: Timestamp, zone: &TimeZone) -> String {
    let Ok(modified) = Timestamp::try_from(modified) else {
        return String::new();
    };
    let elapsed = Duration::try_from(now.duration_since(modified)).unwrap_or_default();
    let minutes = elapsed.as_secs() / 60;
    if minutes < 1 {
        return "just now".to_owned();
    }
    if minutes < 60 {
        return format!("{minutes} min ago");
    }
    let day = modified.to_zoned(zone.clone()).date();
    let today = now.to_zoned(zone.clone()).date();
    if day == today {
        return match minutes / 60 {
            1 => "1 hour ago".to_owned(),
            hours => format!("{hours} hours ago"),
        };
    }
    if today
        .checked_sub(1.day())
        .is_ok_and(|yesterday| yesterday == day)
    {
        return "yesterday".to_owned();
    }
    let format = match day.year() == today.year() {
        true => "%b %-d",
        false => "%b %-d, %Y",
    };
    day.strftime(format).to_string()
}
