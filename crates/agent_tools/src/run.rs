use std::time::{Duration, SystemTime};

use memory::store::RunId;

/// A server may stay open for days. After a pause like this the agent does something else.
const PAUSE: Duration = Duration::from_mins(30);

pub(crate) struct Run {
    id: RunId,
    last_call: SystemTime,
}

impl Run {
    pub fn begin(now: SystemTime) -> Self {
        Self::resume(RunId::begin(), now)
    }

    /// Continues a run that another process of the same conversation began.
    pub fn resume(id: RunId, now: SystemTime) -> Self {
        Self { id, last_call: now }
    }

    pub fn id(&self) -> RunId {
        self.id
    }

    /// The run that a call at this time belongs to.
    pub fn at(&mut self, now: SystemTime) -> RunId {
        if now
            .duration_since(self.last_call)
            .is_ok_and(|pause| pause > PAUSE)
        {
            self.id = RunId::begin();
        }
        self.last_call = now;
        self.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_ends_with_a_long_pause_and_not_with_a_long_session() {
        let mut now = SystemTime::now();
        let mut run = Run::begin(now);
        let first = run.id();
        for _ in 0..10 {
            now += PAUSE;
            assert_eq!(run.at(now), first);
        }
        assert_ne!(run.at(now + PAUSE + Duration::from_secs(1)), first);
    }
}
