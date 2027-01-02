//! Diagrams, formulas and SVG are read and painted by functions that call themselves, which the
//! small stacks of the system's worker threads have no room for.

use std::thread;

const STACK: usize = 16 * 1024 * 1024;

/// Does the work on a thread with a large stack and waits for it. `None` when it panics, so that a
/// picture cannot end the app.
pub fn with_large_stack<T: Send>(name: &str, work: impl FnOnce() -> T + Send) -> Option<T> {
    thread::scope(|scope| {
        let worker = thread::Builder::new()
            .name(name.into())
            .stack_size(STACK)
            .spawn_scoped(scope, work);
        match worker {
            Ok(worker) => worker.join().ok(),
            Err(error) => {
                log::error!("no thread for {name}: {error}");
                None
            }
        }
    })
}
