//! Where the running program begins in memory. The system puts it somewhere else at each start, so an
//! address says something to others only as a distance from there.
#![allow(unsafe_code)]

#[cfg(unix)]
pub fn image_base() -> Option<usize> {
    use std::{ffi::c_void, mem::MaybeUninit};

    let mut found = MaybeUninit::<libc::Dl_info>::zeroed();
    let inside = image_base as *const () as *const c_void;
    // SAFETY: `found` is valid for writes, and every field of it may be zero.
    let found = unsafe {
        let is_found = libc::dladdr(inside, found.as_mut_ptr()) != 0;
        is_found.then(|| found.assume_init())
    };
    found
        .map(|found| found.dli_fbase as usize)
        .filter(|base| *base != 0)
}

#[cfg(windows)]
pub fn image_base() -> Option<usize> {
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;

    // SAFETY: without a name it returns the program itself, which stays loaded.
    let program = unsafe { GetModuleHandleW(None) };
    program.ok().map(|program| program.0 as usize)
}
