use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

use rustc_hash::FxHashMap;

/// The timers of one plugin, ordered by when they are due.
#[derive(Default)]
pub(crate) struct Timers {
    due: BTreeSet<(Instant, u32)>,
    deadlines: FxHashMap<u32, Instant>,
}

impl Timers {
    pub(crate) fn set(&mut self, id: u32, now: Instant, delay: Duration) {
        self.clear(id);
        // Browsers fire a timer at once when its delay does not fit in 31 bits.
        let longest = Duration::from_millis(i32::MAX as u64);
        let deadline = now
            + if delay > longest {
                Duration::ZERO
            } else {
                delay
            };
        self.deadlines.insert(id, deadline);
        self.due.insert((deadline, id));
    }

    pub(crate) fn clear(&mut self, id: u32) {
        if let Some(deadline) = self.deadlines.remove(&id) {
            self.due.remove(&(deadline, id));
        }
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.due.first().map(|&(deadline, _)| deadline)
    }

    pub(crate) fn pop_due(&mut self, now: Instant) -> Option<u32> {
        let &(deadline, id) = self.due.first()?;
        if deadline > now {
            return None;
        }
        self.clear(id);
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn timers_fire_in_order_and_once() {
        let now = Instant::now();
        let mut timers = Timers::default();
        timers.set(1, now, Duration::from_millis(20));
        timers.set(2, now, Duration::from_millis(10));
        timers.set(3, now, Duration::from_millis(30));
        timers.clear(3);
        assert_eq!(
            timers.next_deadline(),
            Some(now + Duration::from_millis(10))
        );
        assert_eq!(timers.pop_due(now), None);
        let later = now + Duration::from_millis(40);
        assert_eq!(timers.pop_due(later), Some(2));
        assert_eq!(timers.pop_due(later), Some(1));
        assert_eq!(timers.pop_due(later), None);
        assert_eq!(timers.next_deadline(), None);
    }
}
