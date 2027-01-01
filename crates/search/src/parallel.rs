use std::{
    panic::resume_unwind,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use crate::cancel::{CancelToken, Cancelled};

const MOST_THREADS: usize = 4;

/// Does `count` pieces of work, such as reading notes, on a few threads and gives the results in
/// order. Runs on the calling thread too, so call it from a background one.
pub fn in_parallel<T: Send>(
    count: usize,
    cancel: &CancelToken,
    work: impl Fn(usize) -> T + Sync,
) -> Result<Vec<T>, Cancelled> {
    let next = AtomicUsize::new(0);
    let run = || {
        let mut done = Vec::new();
        while !cancel.is_cancelled() {
            let index = next.fetch_add(1, Ordering::Relaxed);
            if index >= count {
                break;
            }
            done.push((index, work(index)));
        }
        done
    };
    // One core stays free for the window.
    let cores = thread::available_parallelism().map_or(1, usize::from);
    let threads = (cores - 1).clamp(1, MOST_THREADS).min(count);
    let mut done = thread::scope(|scope| {
        let others: Vec<_> = (1..threads)
            .map_while(|_| thread::Builder::new().spawn_scoped(scope, run).ok())
            .collect();
        let mut done = run();
        for other in others {
            match other.join() {
                Ok(more) => done.extend(more),
                Err(panic) => resume_unwind(panic),
            }
        }
        done
    });
    cancel.check()?;
    done.sort_unstable_by_key(|(index, _)| *index);
    Ok(done.into_iter().map(|(_, result)| result).collect())
}
