use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
};

use crate::{
    Error, FileName, Result, Vault,
    path::{CONFIG_FOLDER, VaultPath},
    snapshot::FileId,
    state::{config_folder, is_vault_owned},
};

/// The right to work in one folder of `.pitaya/cache/`, held until dropped. Only one lock of a name
/// exists at a time, across all processes and threads.
#[derive(Debug)]
pub struct CacheLock {
    _lock: FileLock,
}

/// A lock on a file, held until dropped. A process that this one starts shares its open files for a
/// moment. Closing the file would leave the lock with that process, so this gives it up first.
#[derive(Debug)]
pub(crate) struct FileLock(File);

impl Drop for FileLock {
    fn drop(&mut self) {
        if let Err(error) = file_lock::unlock(&self.0) {
            log::warn!("a lock lasts until its file is closed: {error}");
        }
    }
}

impl Vault {
    /// Waits for the lock of `.pitaya/cache/<name>/`. Does not create the folder.
    pub fn lock_cache(&self, name: &FileName) -> Result<CacheLock> {
        let (_, lock) = self.cache_folder(name.as_str())?;
        match lock_file(&lock) {
            Ok(lock) => Ok(CacheLock { _lock: lock }),
            Err(error) => Err(Error::io(&lock, error)),
        }
    }

    /// Deletes `.pitaya/cache/<name>/` and its lock. Creates nothing when they do not exist.
    pub fn remove_cache(&self, name: &FileName) -> Result<()> {
        let (folder, lock) = self.cache_folder(name.as_str())?;
        if !folder.exists() && !lock.exists() {
            return Ok(());
        }
        let _held = self.lock_cache(name)?;
        remove(&folder, &lock).map_err(|error| Error::io(&folder, error))
    }

    pub(crate) fn cache_folder(&self, name: &str) -> Result<(PathBuf, PathBuf)> {
        let cache = config_folder().child("cache");
        let folder = cache.child(name);
        let lock = cache.child(&format!("{name}.lock"));
        for path in [&folder, &lock] {
            if is_vault_owned(path) {
                return Err(Error::Reserved(path.clone()));
            }
        }
        let locate = |path: &VaultPath| Ok::<_, Error>(self.inner.locate(path)?.location);
        Ok((locate(&folder)?, locate(&lock)?))
    }
}

pub(crate) fn lock_path(folder: &Path) -> PathBuf {
    let mut name = OsString::from(folder);
    name.push(".lock");
    name.into()
}

pub(crate) fn lock_file(location: &Path) -> io::Result<FileLock> {
    wait_for(location, file_lock::lock)
}

/// Any number of processes can share a lock, while nobody has it alone.
pub(crate) fn share_lock_file(location: &Path) -> io::Result<FileLock> {
    wait_for(location, file_lock::lock_shared)
}

fn wait_for(location: &Path, lock: impl Fn(&File) -> io::Result<()>) -> io::Result<FileLock> {
    loop {
        let file = open_lock(location)?;
        lock(&file)?;
        let lock = FileLock(file);
        if is_in_place(&lock.0, location)? {
            return Ok(lock);
        }
    }
}

/// Returns nothing when another process or thread holds the lock.
pub(crate) fn try_lock_file(location: &Path) -> io::Result<Option<FileLock>> {
    let file = open_lock(location)?;
    match file_lock::try_lock(&file) {
        Ok(()) => {
            let lock = FileLock(file);
            Ok(is_in_place(&lock.0, location)?.then_some(lock))
        }
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// The caller holds the lock. The lock file goes last, so whoever waits for it finds no folder.
pub(crate) fn remove(folder: &Path, lock: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => fs::remove_file(lock),
    }
}

/// Creates a folder in `.pitaya`, and the folders on the way to it. It fails when the vault itself is
/// gone, because a vault that was moved must not start anew where it was.
pub fn create_config_folder(location: &Path) -> io::Result<()> {
    let is_outermost = location.file_name() == Some(OsStr::new(CONFIG_FOLDER));
    match fs::create_dir(location) {
        Err(error) if error.kind() == io::ErrorKind::NotFound && !is_outermost => {
            create_config_folder(location.parent().ok_or(error)?)?;
            create_config_folder(location)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists && location.is_dir() => Ok(()),
        created => created,
    }
}

fn open_lock(location: &Path) -> io::Result<File> {
    if let Some(folder) = location.parent() {
        create_config_folder(folder)?;
    }
    File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(location)
}

/// Tells whether a lock file was deleted by its previous holder while this process waited for it.
fn is_in_place(file: &File, location: &Path) -> io::Result<bool> {
    match FileId::at(location) {
        Ok(current) => Ok(current == FileId::of(file)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lock_ends_while_a_starting_process_still_has_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let location = folder.path().join("vault.lock");
        let held = try_lock_file(&location).unwrap().unwrap();
        let inherited = held.0.try_clone().unwrap();
        assert!(try_lock_file(&location).unwrap().is_none());
        drop(held);
        assert!(try_lock_file(&location).unwrap().is_some());
        drop(inherited);
    }
}
