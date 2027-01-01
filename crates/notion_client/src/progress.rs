use std::{
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::{Error, Result};

const LONGEST_SLEEP: Duration = Duration::from_millis(50);

/// How far a download is. Another thread can watch it, and stop it.
#[derive(Debug, Default)]
pub struct Progress {
    pub(crate) pages: AtomicUsize,
    pub(crate) known: AtomicUsize,
    pub(crate) files: AtomicUsize,
    is_stopped: AtomicBool,
}

impl Progress {
    /// How many pages and databases are here.
    pub fn pages(&self) -> usize {
        self.pages.load(Ordering::Relaxed)
    }

    /// How many are found so far. It grows while pages are read.
    pub fn known(&self) -> usize {
        self.known.load(Ordering::Relaxed)
    }

    pub fn files(&self) -> usize {
        self.files.load(Ordering::Relaxed)
    }

    pub fn stop(&self) {
        self.is_stopped.store(true, Ordering::Relaxed);
    }

    pub(crate) fn add_file(&self) {
        self.files.fetch_add(1, Ordering::Relaxed);
    }

    /// Fails once it is stopped. Who uses the result of a download asks this before, because the stop
    /// can come after the last request.
    pub fn check(&self) -> Result<()> {
        match self.is_stopped.load(Ordering::Relaxed) {
            true => Err(Error::Stopped),
            false => Ok(()),
        }
    }

    pub(crate) fn sleep_until(&self, time: Instant) -> Result<()> {
        loop {
            self.check()?;
            let left = time.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            thread::sleep(left.min(LONGEST_SLEEP));
        }
    }
}
