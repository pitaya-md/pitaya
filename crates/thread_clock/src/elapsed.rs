use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock(Instant);

impl Clock {
    pub(crate) fn current() -> Self {
        Self(Instant::now())
    }

    pub(crate) fn read(self) -> Option<Duration> {
        Some(self.0.elapsed())
    }
}
