#![allow(unsafe_code)]

use std::{
    fs::{File, TryLockError},
    io,
    os::fd::AsRawFd,
};

use libc::{F_OFD_SETLK, F_OFD_SETLKW, F_RDLCK, F_UNLCK, F_WRLCK};

pub fn lock(file: &File) -> io::Result<()> {
    set(file, F_OFD_SETLKW, F_WRLCK as _)
}

/// The file must be open for reading.
pub fn lock_shared(file: &File) -> io::Result<()> {
    set(file, F_OFD_SETLKW, F_RDLCK as _)
}

pub fn try_lock(file: &File) -> Result<(), TryLockError> {
    set(file, F_OFD_SETLK, F_WRLCK as _).map_err(|error| match error.raw_os_error() {
        Some(libc::EAGAIN | libc::EACCES) => TryLockError::WouldBlock,
        _ => TryLockError::Error(error),
    })
}

pub fn unlock(file: &File) -> io::Result<()> {
    set(file, F_OFD_SETLK, F_UNLCK as _)
}

fn set(file: &File, command: libc::c_int, kind: libc::c_short) -> io::Result<()> {
    // SAFETY: `flock64` holds only numbers. Zero for the start and the length is the whole file, and
    // these commands want zero for the process.
    let mut whole: libc::flock64 = unsafe { std::mem::zeroed() };
    whole.l_type = kind;
    whole.l_whence = libc::SEEK_SET as _;
    loop {
        // SAFETY: the file stays open during the call, and these commands read one `flock64`, also on
        // processors of 32 bits.
        let set = unsafe { libc::fcntl(file.as_raw_fd(), command, &raw const whole) };
        if set != -1 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_open_file_has_the_lock_alone_until_it_gives_it_up() {
        let folder = tempfile::tempdir().unwrap();
        let open = || {
            File::options()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(folder.path().join("lock"))
                .unwrap()
        };
        let (first, second) = (open(), open());

        try_lock(&first).unwrap();
        assert!(matches!(try_lock(&second), Err(TryLockError::WouldBlock)));
        drop(open());
        assert!(matches!(try_lock(&second), Err(TryLockError::WouldBlock)));

        unlock(&first).unwrap();
        lock_shared(&first).unwrap();
        lock_shared(&second).unwrap();
        assert!(matches!(try_lock(&second), Err(TryLockError::WouldBlock)));

        drop(first);
        lock(&second).unwrap();
    }
}
