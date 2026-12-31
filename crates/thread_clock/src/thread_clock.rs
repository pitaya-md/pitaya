//! Reads the processor time of one thread from any other thread.
#![allow(unsafe_code)]

use std::time::Duration;

#[cfg(target_vendor = "apple")]
#[path = "apple.rs"]
mod platform;
#[cfg(any(target_os = "linux", target_os = "android"))]
#[path = "linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "windows.rs"]
mod platform;
/// Without a thread clock this counts the time since the clock was made, idle time included.
#[cfg(not(any(
    target_vendor = "apple",
    target_os = "linux",
    target_os = "android",
    windows
)))]
#[path = "elapsed.rs"]
mod platform;

/// The processor time of the thread that made it.
#[derive(Clone, Copy, Debug)]
pub struct ThreadClock(platform::Clock);

impl ThreadClock {
    pub fn current() -> Self {
        Self(platform::Clock::current())
    }

    /// The time that the thread has run for, or `None` when the thread is gone.
    pub fn read(&self) -> Option<Duration> {
        self.0.read()
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::mpsc, thread, time::Instant};

    use super::*;

    #[test]
    fn it_counts_work_and_not_waiting() {
        let (clock, clocks) = mpsc::channel();
        let (finish, finished) = mpsc::channel::<()>();
        let worker = thread::spawn(move || {
            clock.send(ThreadClock::current()).unwrap();
            let start = Instant::now();
            while start.elapsed() < Duration::from_millis(60) {
                std::hint::black_box(0);
            }
            clock.send(ThreadClock::current()).unwrap();
            finished.recv().unwrap();
        });
        let clock = clocks.recv().unwrap();
        clocks.recv().unwrap();
        let worked = clock.read().unwrap();
        assert!(worked > Duration::from_millis(1), "{worked:?}");
        thread::sleep(Duration::from_millis(80));
        let waited = clock.read().unwrap() - worked;
        assert!(waited < Duration::from_millis(20), "{waited:?}");
        finish.send(()).unwrap();
        worker.join().unwrap();
    }
}
