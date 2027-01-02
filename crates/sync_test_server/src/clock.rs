use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use sync_client::Clock;

/// Time that passes only when someone sleeps or asks for it.
pub struct TestClock(Mutex<SystemTime>);

impl Default for TestClock {
    fn default() -> Self {
        Self(Mutex::new(UNIX_EPOCH + Duration::from_secs(1_800_000_000)))
    }
}

impl TestClock {
    pub fn advance(&self, duration: Duration) {
        *self.0.lock() += duration;
    }

    pub fn go_back(&self, duration: Duration) {
        *self.0.lock() -= duration;
    }
}

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        *self.0.lock()
    }

    fn sleep(&self, duration: Duration) {
        self.advance(duration);
    }
}
