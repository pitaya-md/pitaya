use std::{mem::MaybeUninit, time::Duration};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Clock(Option<libc::clockid_t>);

impl Clock {
    pub(crate) fn current() -> Self {
        let mut clock = MaybeUninit::uninit();
        // SAFETY: `pthread_self` is always a live thread, and `clock` has room for the answer.
        let status =
            unsafe { libc::pthread_getcpuclockid(libc::pthread_self(), clock.as_mut_ptr()) };
        // SAFETY: the call filled `clock` when it returned zero.
        Self((status == 0).then(|| unsafe { clock.assume_init() }))
    }

    pub(crate) fn read(self) -> Option<Duration> {
        let mut time = MaybeUninit::<libc::timespec>::uninit();
        // SAFETY: `time` has room for the answer. The kernel checks the clock, so one whose thread
        // is gone is an error.
        let status = unsafe { libc::clock_gettime(self.0?, time.as_mut_ptr()) };
        if status != 0 {
            return None;
        }
        // SAFETY: the call filled `time` when it returned zero.
        let time = unsafe { time.assume_init() };
        Some(Duration::new(
            u64::try_from(time.tv_sec).ok()?,
            u32::try_from(time.tv_nsec).ok()?,
        ))
    }
}
