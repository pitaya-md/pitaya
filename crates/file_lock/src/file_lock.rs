//! Locks on an open file. They end when the file is closed.
//!
//! Android refuses the locks of the standard library, which are of `flock`, on the storage that apps
//! share. There these are the locks of an open file description, with the same rules.

#[cfg(any(target_os = "android", target_os = "linux"))]
#[cfg_attr(target_os = "linux", allow(dead_code))]
mod open_file;

#[cfg(target_os = "android")]
pub use open_file::{lock, lock_shared, try_lock, unlock};
#[cfg(not(target_os = "android"))]
pub use standard::{lock, lock_shared, try_lock, unlock};

#[cfg(not(target_os = "android"))]
mod standard {
    use std::{
        fs::{File, TryLockError},
        io,
    };

    pub fn lock(file: &File) -> io::Result<()> {
        file.lock()
    }

    pub fn lock_shared(file: &File) -> io::Result<()> {
        file.lock_shared()
    }

    pub fn try_lock(file: &File) -> Result<(), TryLockError> {
        file.try_lock()
    }

    pub fn unlock(file: &File) -> io::Result<()> {
        file.unlock()
    }
}
