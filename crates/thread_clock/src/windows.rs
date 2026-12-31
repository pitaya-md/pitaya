use std::time::Duration;

use windows::{
    Win32::{
        Foundation::{CloseHandle, FILETIME, HANDLE},
        System::Threading::{
            GetCurrentThread, GetCurrentThreadId, GetThreadTimes, OpenThread,
            THREAD_QUERY_LIMITED_INFORMATION,
        },
    },
    core::Result,
};

/// Windows gives the number of a thread that is gone to a new one, so `created` tells them apart.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock {
    thread: u32,
    created: Option<Duration>,
}

impl Clock {
    pub(crate) fn current() -> Self {
        // SAFETY: neither call has conditions, and the handle is of the thread that is running.
        let (thread, times) = unsafe { (GetCurrentThreadId(), times(GetCurrentThread())) };
        Self {
            thread,
            created: times.ok().map(|times| times.created),
        }
    }

    pub(crate) fn read(self) -> Option<Duration> {
        // SAFETY: the call has no conditions. A number that names no thread is an error.
        let handle =
            unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, self.thread) }.ok()?;
        // SAFETY: `handle` is open until the next call, which closes it once.
        let times = unsafe { times(handle) };
        // SAFETY: as above.
        unsafe { CloseHandle(handle) }.ok()?;
        let times = times.ok()?;
        (Some(times.created) == self.created).then_some(times.worked)
    }
}

struct Times {
    created: Duration,
    worked: Duration,
}

/// # Safety
///
/// `thread` must be an open handle of a thread.
unsafe fn times(thread: HANDLE) -> Result<Times> {
    let [mut created, mut ended, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the caller has the handle open, and each time has room for its answer.
    unsafe { GetThreadTimes(thread, &mut created, &mut ended, &mut kernel, &mut user) }?;
    Ok(Times {
        created: duration(created),
        worked: duration(kernel) + duration(user),
    })
}

fn duration(time: FILETIME) -> Duration {
    let ticks = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    Duration::from_nanos_u128(u128::from(ticks) * 100)
}
