//! Interrupts runtimes that use too much processor time. One thread watches every runtime.

use std::{
    sync::{Condvar, LazyLock, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use rustc_hash::FxHashMap;
use thread_clock::ThreadClock;

use crate::engine::Interrupt;

/// The system clock of a thread is this coarse, so looking again any sooner tells nothing new.
const SHORTEST_WAIT: Duration = Duration::from_millis(1);

static WATCHDOG: LazyLock<&'static Watchdog> = LazyLock::new(|| {
    let watchdog: &'static Watchdog = Box::leak(Box::default());
    let started = thread::Builder::new()
        .name("plugin watchdog".to_owned())
        .stack_size(128 << 10)
        .spawn(move || watchdog.serve());
    if let Err(error) = started {
        log::error!("plugins run without a time limit: {error}");
    }
    watchdog
});

#[derive(Default)]
struct Watchdog {
    state: Mutex<State>,
    sooner: Condvar,
}

#[derive(Default)]
struct State {
    turns: FxHashMap<u64, Turn>,
    next_id: u64,
    wakes_at: Option<Instant>,
}

struct Turn {
    clock: ThreadClock,
    limit: Duration,
    /// What the clock shows when the limit is used up.
    expires: Duration,
    look_at: Instant,
    interrupt: Interrupt,
}

/// Limits the calling thread until this is dropped.
pub(crate) struct Watched(u64);

pub(crate) fn watch(limit: Duration, interrupt: Interrupt) -> Watched {
    let clock = ThreadClock::current();
    let look_at = Instant::now() + limit;
    let mut state = WATCHDOG.state();
    let id = state.next_id;
    state.next_id += 1;
    state.turns.insert(
        id,
        Turn {
            clock,
            limit,
            expires: clock.read().unwrap_or_default() + limit,
            look_at,
            interrupt,
        },
    );
    if state.wakes_at.is_none_or(|wakes_at| look_at < wakes_at) {
        WATCHDOG.sooner.notify_one();
    }
    Watched(id)
}

impl Drop for Watched {
    fn drop(&mut self) {
        WATCHDOG.state().turns.remove(&self.0);
    }
}

impl Watchdog {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn serve(&self) {
        let mut state = self.state();
        loop {
            let now = Instant::now();
            let mut exceeded = Vec::new();
            state.turns.retain(|_, turn| {
                let is_within_limit = turn.is_within_limit(now);
                if !is_within_limit {
                    exceeded.push((turn.interrupt.clone(), turn.limit));
                }
                is_within_limit
            });
            if !exceeded.is_empty() {
                drop(state);
                for (interrupt, limit) in exceeded {
                    interrupt.announce_timeout(limit);
                }
                state = self.state();
                continue;
            }
            state.wakes_at = state.turns.values().map(|turn| turn.look_at).min();
            state = match state.wakes_at {
                Some(wakes_at) => {
                    self.sooner
                        .wait_timeout(state, wakes_at.saturating_duration_since(now))
                        .unwrap_or_else(PoisonError::into_inner)
                        .0
                }
                None => self
                    .sooner
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner),
            };
        }
    }
}

impl Turn {
    fn is_within_limit(&mut self, now: Instant) -> bool {
        if self.look_at > now {
            return true;
        }
        let used = self.clock.read().unwrap_or_default();
        if used >= self.expires {
            self.interrupt.exceed_time();
            return false;
        }
        self.look_at = now + (self.expires - used).max(SHORTEST_WAIT);
        true
    }
}
