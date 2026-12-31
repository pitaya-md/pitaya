//! Lookups of files that another program may be replacing.

use std::{
    fs::{self, File, Metadata},
    io,
    path::Path,
};

const LOOKS: usize = 3;

/// Reports that a file is missing only after looking again.
///
/// On macOS a lookup can fail for a file that is there. When a program swaps in a new version and
/// deletes the old one, a lookup that has just found the old file ends with "not found".
pub(crate) fn lookup<T>(mut look: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 1..LOOKS {
        match when_free(&mut look) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            found => return found,
        }
    }
    when_free(look)
}

/// Tries again while another program has the file for a moment. Windows refuses to open, replace or
/// delete a file then, for example when a virus scanner reads it or a new version takes its place.
#[cfg(windows)]
pub(crate) fn when_free<T>(mut act: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    const ACCESS_DENIED: i32 = 5;
    const SHARING_VIOLATION: i32 = 32;
    const LOCK_VIOLATION: i32 = 33;
    const PAUSES: [u64; 6] = [1, 5, 10, 20, 40, 80];

    for pause in PAUSES {
        match act() {
            Err(error)
                if matches!(
                    error.raw_os_error(),
                    Some(ACCESS_DENIED | SHARING_VIOLATION | LOCK_VIOLATION)
                ) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(pause));
            }
            done => return done,
        }
    }
    act()
}

#[cfg(not(windows))]
pub(crate) fn when_free<T>(act: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    act()
}

pub(crate) fn read(location: &Path) -> io::Result<Vec<u8>> {
    lookup(|| fs::read(location))
}

pub(crate) fn open(location: &Path) -> io::Result<File> {
    lookup(|| File::open(location))
}

/// Does not follow a symbolic link.
pub(crate) fn metadata(location: &Path) -> io::Result<Metadata> {
    lookup(|| fs::symlink_metadata(location))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn missing() -> io::Error {
        io::ErrorKind::NotFound.into()
    }

    #[test]
    fn one_failed_lookup_is_no_proof_that_a_file_is_gone() {
        let mut answers = vec![Ok("text"), Err(missing())];
        assert_eq!(lookup(|| answers.pop().unwrap()).unwrap(), "text");
    }

    #[test]
    fn a_missing_file_and_other_errors_are_reported() {
        let folder = tempfile::tempdir().unwrap();
        let error = read(&folder.path().join("missing")).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let mut looks = 0;
        let error = lookup(|| {
            looks += 1;
            Err::<(), _>(io::ErrorKind::PermissionDenied.into())
        });
        assert_eq!(error.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(looks, 1);
    }
}
