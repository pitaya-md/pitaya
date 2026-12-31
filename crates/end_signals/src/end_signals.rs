//! Tells an app on Linux that the system wants it to end, so that it can save first.
#![cfg(target_os = "linux")]
#![allow(unsafe_code)]

use std::{
    io::{self, PipeReader, Read as _},
    mem::MaybeUninit,
    os::fd::IntoRawFd as _,
    ptr,
    sync::atomic::{AtomicI32, Ordering},
};

use libc::c_int;

/// The end of the session or `kill`, ctrl-c in a terminal, and the end of that terminal.
const SIGNALS: [c_int; 3] = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];

/// Where the handler writes. It stays open for good, because a signal can come at any time.
static WRITER: AtomicI32 = AtomicI32::new(-1);

/// While one is there, the first signal of each kind that asks the process to end does not end it.
/// The second one does, for an app that hangs. Programs that the process starts are not affected.
pub struct EndSignals(PipeReader);

impl EndSignals {
    /// Call it once.
    pub fn watch() -> io::Result<Self> {
        let (reader, writer) = io::pipe()?;
        WRITER.store(writer.into_raw_fd(), Ordering::Release);
        for signal in SIGNALS {
            if !is_ignored(signal)? {
                handle(signal)?;
            }
        }
        Ok(Self(reader))
    }

    /// Blocks until a signal comes.
    pub fn wait(&mut self) -> io::Result<()> {
        self.0.read_exact(&mut [0])
    }
}

/// Whether who started the process wants it to go on, as `nohup` does.
fn is_ignored(signal: c_int) -> io::Result<bool> {
    let mut action = MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: nothing changes without a new action, and `action` has room for the answer.
    let status = unsafe { libc::sigaction(signal, ptr::null(), action.as_mut_ptr()) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the call filled `action` when it returned zero.
    Ok(unsafe { action.assume_init() }.sa_sigaction == libc::SIG_IGN)
}

fn handle(signal: c_int) -> io::Result<()> {
    // SAFETY: zeros are an action without flags, with an empty set of signals.
    let mut action: libc::sigaction = unsafe { MaybeUninit::zeroed().assume_init() };
    action.sa_sigaction = pass_on as extern "C" fn(c_int) as libc::sighandler_t;
    action.sa_flags = libc::SA_RESTART | libc::SA_RESETHAND;
    // SAFETY: `pass_on` does only what a handler may do.
    let status = unsafe { libc::sigaction(signal, &raw const action, ptr::null_mut()) };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// It interrupts any thread anywhere, so it only makes a call that is allowed there, and leaves the
/// last error as it was. The pipe has room, because each signal comes here once.
extern "C" fn pass_on(_: c_int) {
    // SAFETY: the C library has the last error of this thread there, and `write` reads one byte.
    unsafe {
        let error = libc::__errno_location();
        let before = *error;
        libc::write(WRITER.load(Ordering::Acquire), [0_u8].as_ptr().cast(), 1);
        *error = before;
    }
}
