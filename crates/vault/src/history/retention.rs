use std::time::{Duration, SystemTime};

use jiff::{Timestamp, tz::TimeZone};

use super::NoteVersion;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const KEEP_ALL: Duration = DAY;
const KEEP_DAILY: Duration = Duration::from_secs(30 * DAY.as_secs());
/// The most that the history of a vault takes on the disk.
pub(super) const MOST_BYTES: u64 = 200 * 1024 * 1024;

/// Which of the versions, given the oldest first, go: all but the last one of each day after a
/// day, and every one after thirty days.
pub(super) fn expired(versions: &[NoteVersion], now: SystemTime) -> Vec<NoteVersion> {
    let mut kept_day = None;
    let mut expired = Vec::new();
    for version in versions.iter().rev() {
        let age = now.duration_since(version.saved).unwrap_or_default();
        if age <= KEEP_ALL {
            continue;
        }
        let day = Timestamp::try_from(version.saved)
            .map(|saved| saved.to_zoned(TimeZone::system()).date())
            .ok();
        if age > KEEP_DAILY || day == kept_day {
            expired.push(version.clone());
        } else {
            kept_day = day;
        }
    }
    expired
}
