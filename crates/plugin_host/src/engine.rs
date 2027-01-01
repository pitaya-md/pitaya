//! One Hermes runtime with a bound on time and on memory.

use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use rusty_hermes::{Error, InterruptHandle, Runtime, RuntimeConfig, Value};

use crate::{
    plugin::{FormFactor, StopReason},
    watchdog,
};

/// Each build has the guest of its own device alone. The tests need both.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
static GUEST: Option<&[u8]> = Some(include_bytes!(concat!(env!("OUT_DIR"), "/guest.hbc")));
#[cfg(any(target_os = "android", target_os = "ios"))]
static GUEST: Option<&[u8]> = None;
#[cfg(any(
    target_os = "android",
    target_os = "ios",
    test,
    feature = "test-support"
))]
static PHONE_GUEST: Option<&[u8]> = Some(include_bytes!(concat!(env!("OUT_DIR"), "/phone.hbc")));
#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    test,
    feature = "test-support"
)))]
static PHONE_GUEST: Option<&[u8]> = None;
const GUEST_URL: &str = "pitaya:guest";
static INTL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/intl.hbc"));
const INTL_URL: &str = "pitaya:intl";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Live memory after a collection, typed arrays and strings included.
    pub memory: usize,
    /// The processor time that a plugin may use without returning to its event loop.
    pub turn: Duration,
    /// The same bound while the plugin's bundle is evaluated and enabled.
    pub startup: Duration,
}

impl Limits {
    /// A phone ends an application that takes too much memory, with every plugin in it.
    pub fn of_phone() -> Self {
        Self {
            memory: 128 << 20,
            ..Self::default()
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory: 512 << 20,
            turn: Duration::from_secs(5),
            startup: Duration::from_secs(30),
        }
    }
}

/// Stops a runtime from any thread.
#[derive(Clone, Default)]
pub(crate) struct Interrupt(Arc<InterruptState>);

#[derive(Default)]
struct InterruptState {
    handle: OnceLock<InterruptHandle>,
    out_of_memory: AtomicBool,
    timed_out: AtomicBool,
    dropped: AtomicBool,
    on_timeout: OnceLock<Box<dyn Fn(StopReason) + Send + Sync>>,
}

impl Interrupt {
    pub(crate) fn drop_plugin(&self) {
        self.0.dropped.store(true, Ordering::Release);
        self.trigger();
    }

    pub(crate) fn is_dropped(&self) -> bool {
        self.0.dropped.load(Ordering::Acquire)
    }

    fn is_out_of_memory(&self) -> bool {
        self.0.out_of_memory.load(Ordering::Acquire)
    }

    fn is_timed_out(&self) -> bool {
        self.0.timed_out.load(Ordering::Acquire)
    }

    pub(crate) fn exceed_time(&self) {
        self.0.timed_out.store(true, Ordering::Release);
        self.trigger();
    }

    /// Hears of a timeout right away. The runtime itself can take seconds more to stop, because
    /// Hermes does not interrupt a regular expression.
    pub(crate) fn on_timeout(&self, hear: impl Fn(StopReason) + Send + Sync + 'static) {
        let _ = self.0.on_timeout.set(Box::new(hear));
    }

    pub(crate) fn announce_timeout(&self, limit: Duration) {
        if let Some(hear) = self.0.on_timeout.get() {
            hear(StopReason::TimedOut(limit));
        }
    }

    fn exceed_memory(&self) {
        self.0.out_of_memory.store(true, Ordering::Release);
        self.trigger();
    }

    fn trigger(&self) {
        if let Some(handle) = self.0.handle.get() {
            handle.trigger_timeout();
        }
    }
}

pub(crate) struct Engine {
    runtime: Runtime,
    interrupt: Interrupt,
}

impl Engine {
    pub(crate) fn new(limits: Limits, interrupt: Interrupt) -> Result<Self, StopReason> {
        let on_trip = interrupt.clone();
        // `max_heap_size` ignores memory that lives outside the JavaScript heap, such as typed
        // arrays. The tripwire counts it, and interrupts instead of aborting.
        let config = RuntimeConfig::builder()
            .enable_block_scoping(true)
            .enable_async_generators(true)
            .max_heap_size(limits.memory)
            .gc_tripwire(limits.memory, move |_| on_trip.exceed_memory())
            .build();
        let runtime = Runtime::with_config(config).map_err(|error| engine_failure(&error))?;
        let _ = interrupt.0.handle.set(runtime.interrupt_handle());
        Ok(Self { runtime, interrupt })
    }

    pub(crate) fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    pub(crate) fn guest_boot(
        &self,
        device: FormFactor,
    ) -> rusty_hermes::Result<rusty_hermes::Function<'_>> {
        let guest = match device {
            FormFactor::Desktop => GUEST,
            FormFactor::Phone | FormFactor::Tablet => PHONE_GUEST,
        };
        let guest = guest.ok_or_else(|| {
            Error::RuntimeError(format!("this build has no guest for a {device:?}"))
        })?;
        self.runtime.eval_bytes(guest, GUEST_URL)?.into_function()
    }

    pub(crate) fn intl_installer(runtime: &Runtime) -> rusty_hermes::Result<Value<'_>> {
        runtime.eval_bytes(INTL, INTL_URL)
    }

    /// Runs `work` until it returns or uses up `limit`. The runtime is unusable after an error.
    pub(crate) fn run<T>(
        &self,
        limit: Duration,
        work: impl FnOnce(&Watch<'_>) -> rusty_hermes::Result<T>,
    ) -> Result<T, Interruption> {
        let watch = Watch(&self.interrupt);
        let turn = watchdog::watch(limit, self.interrupt.clone());
        let result = work(&watch);
        drop(turn);
        if self.interrupt.is_dropped() {
            return Err(Interruption::Stop(StopReason::Dropped));
        }
        if self.interrupt.is_out_of_memory() {
            return Err(Interruption::Stop(StopReason::OutOfMemory));
        }
        if self.interrupt.is_timed_out() {
            return Err(Interruption::Stop(StopReason::TimedOut(limit)));
        }
        result.map_err(|error| match &error {
            Error::JsException { .. } => Interruption::Thrown(error),
            Error::Native(message) if message.contains("Out of memory") => {
                Interruption::Stop(StopReason::OutOfMemory)
            }
            _ => Interruption::Stop(engine_failure(&error)),
        })
    }
}

/// Tells an interruption, which JavaScript cannot catch, from an exception of the same name.
pub(crate) struct Watch<'engine>(&'engine Interrupt);

impl Watch<'_> {
    pub(crate) fn is_over(&self) -> bool {
        self.0.is_timed_out() || self.0.is_dropped() || self.0.is_out_of_memory()
    }
}

pub(crate) enum Interruption {
    /// JavaScript threw. The runtime is still good.
    Thrown(Error),
    Stop(StopReason),
}

pub(crate) fn engine_failure(error: &Error) -> StopReason {
    StopReason::Engine(error.to_string())
}

#[cfg(test)]
mod tests {
    use std::thread;

    use super::*;

    const LIMIT: Duration = Duration::from_millis(100);

    #[test]
    fn only_processor_time_counts_against_the_limit() {
        let engine = Engine::new(Limits::default(), Interrupt::default()).unwrap();
        let waited = engine.run(LIMIT, |_| {
            thread::sleep(LIMIT * 3);
            engine.runtime().eval("1").map(drop)
        });
        assert!(waited.is_ok());

        let worked = engine.run(LIMIT, |_| engine.runtime().eval("for (;;) {}").map(drop));
        assert!(matches!(
            worked,
            Err(Interruption::Stop(StopReason::TimedOut(LIMIT)))
        ));
    }
}
