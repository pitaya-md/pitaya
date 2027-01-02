use std::{
    fs::{self, File, FileTimes},
    io,
    path::Path,
};

/// Notes that sort by date keep their order.
pub fn keep_times(original: &Path, copy: &Path) {
    let keep = || {
        let metadata = fs::metadata(original)?;
        let times = FileTimes::new().set_modified(metadata.modified()?);
        #[cfg(target_vendor = "apple")]
        let times = std::os::darwin::fs::FileTimesExt::set_created(times, metadata.created()?);
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(times, metadata.created()?);
        File::options().write(true).open(copy)?.set_times(times)
    };
    let kept: io::Result<()> = keep();
    if let Err(error) = kept {
        log::warn!("could not keep the times of {}: {error}", copy.display());
    }
}
