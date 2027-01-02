use std::{
    fs::{self, File, FileTimes},
    io,
    path::Path,
    time::SystemTime,
};

use jiff::{Timestamp, tz::TimeZone};

/// Notes that sort by date keep their order.
pub fn keep_times(original: &Path, copy: &Path) {
    match fs::metadata(original) {
        Ok(metadata) => set_times(copy, metadata.created().ok(), metadata.modified().ok()),
        Err(error) => log::warn!(
            "could not read the times of {}: {error}",
            original.display()
        ),
    }
}

/// Gives a file the times that the other app has for it. Linux has none for when it was made.
pub fn set_times(file: &Path, created: Option<SystemTime>, changed: Option<SystemTime>) {
    let Some(changed) = changed.or(created) else {
        return;
    };
    let times = FileTimes::new().set_modified(changed);
    #[cfg(target_vendor = "apple")]
    let times = std::os::darwin::fs::FileTimesExt::set_created(times, created.unwrap_or(changed));
    #[cfg(windows)]
    let times = std::os::windows::fs::FileTimesExt::set_created(times, created.unwrap_or(changed));
    let open = File::options().write(true).open(file);
    let set: io::Result<()> = open.and_then(|open| open.set_times(times));
    if let Err(error) = set {
        log::warn!("could not set the times of {}: {error}", file.display());
    }
}

/// The day of a time where the person is, as a property has it.
pub fn day(time: Timestamp) -> String {
    let day = time.to_zoned(TimeZone::system());
    day.strftime("%Y-%m-%d").to_string()
}
