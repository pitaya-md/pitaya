use std::{mem::MaybeUninit, time::Duration};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock(libc::mach_port_t);

impl Clock {
    pub(crate) fn current() -> Self {
        // SAFETY: `pthread_self` is always a live thread, and the port is only borrowed.
        Self(unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) })
    }

    pub(crate) fn read(self) -> Option<Duration> {
        let mut info = MaybeUninit::<libc::thread_basic_info>::uninit();
        let mut count = libc::THREAD_BASIC_INFO_COUNT;
        // SAFETY: `info` has room for `count` integers. The kernel checks the port, so one that
        // names no thread is an error.
        let status = unsafe {
            libc::thread_info(
                self.0,
                libc::THREAD_BASIC_INFO as libc::thread_flavor_t,
                info.as_mut_ptr().cast(),
                &mut count,
            )
        };
        if status != libc::KERN_SUCCESS {
            return None;
        }
        // SAFETY: the kernel filled `info` when it returned success.
        let info = unsafe { info.assume_init() };
        Some(duration(info.user_time) + duration(info.system_time))
    }
}

fn duration(time: libc::time_value_t) -> Duration {
    Duration::from_secs(time.seconds.unsigned_abs().into())
        + Duration::from_micros(time.microseconds.unsigned_abs().into())
}
