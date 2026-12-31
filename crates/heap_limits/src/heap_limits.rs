//! Makes the allocator of Linux give memory back that the app no longer uses.
#![allow(unsafe_code)]

/// Call it before the first thread starts.
///
/// glibc gives a large block its own pages and returns them when the block is freed. Each time that
/// happens it raises the size from which it does so, up to 32 MB. Reading a large vault once then
/// leaves the heap full of gaps that no other program can use. A fixed limit keeps the first one.
pub fn give_back_large_blocks() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        const LARGE: libc::c_int = 128 << 10;
        // SAFETY: `mallopt` takes two numbers, and no other thread runs yet. When it fails, the
        // allocator goes on with its own limit.
        unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, LARGE) };
    }
}
