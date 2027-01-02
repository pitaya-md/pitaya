use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use crate::{
    Error, Result, Vault, VaultPath,
    cache::{self, FileLock, create_config_folder},
    import::clear,
    staging::rename_exclusive,
};

const CACHE: &str = "arrivals";

/// A place on the disk of a vault in which files are completed before they come into it, many at a
/// time. Each file appears whole or not at all, and never replaces another one.
///
/// What a crash leaves here goes away with the next one.
pub struct Arrivals {
    vault: Vault,
    folder: PathBuf,
    lock: PathBuf,
    next: AtomicU64,
    _alone: FileLock,
}

impl Vault {
    /// Waits until nobody else has files on their way into this vault.
    pub fn arrivals(&self) -> Result<Arrivals> {
        let (folder, lock) = self.cache_folder(CACHE)?;
        let failed = |error| Error::io(&folder, error);
        let alone = cache::lock_file(&lock).map_err(failed)?;
        clear(&folder).map_err(failed)?;
        create_config_folder(&folder).map_err(failed)?;
        Ok(Arrivals {
            vault: self.clone(),
            folder,
            lock,
            next: AtomicU64::new(0),
            _alone: alone,
        })
    }
}

impl Arrivals {
    /// Where the next file can be written. Nothing is there yet.
    pub fn next_location(&self) -> PathBuf {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        self.folder.join(number.to_string())
    }

    /// Moves files from their [`next_location`](Self::next_location) into the vault, one after the
    /// other, and then tells the vault of all of them at once. One that fails does not stop the rest.
    pub fn place(&self, files: &[(PathBuf, VaultPath)]) -> Vec<Result<()>> {
        let inner = &self.vault.inner;
        let snapshot = self.vault.snapshot();
        let outermost = |path| match path {
            path if snapshot.contains(path) => path.clone(),
            path => snapshot.outermost_unindexed(path),
        };
        let mut changed: Vec<_> = files.iter().map(|(_, path)| outermost(path)).collect();
        changed.sort_unstable();
        changed.dedup();
        let paths = files.iter().map(|(_, path)| path).chain(&changed);
        let claim = inner.locks.acquire(paths.map(|path| inner.key(path)));
        let placed = files.iter().map(|(from, to)| self.place_one(from, to));
        let placed = placed.collect();
        self.vault.settle(claim, &changed);
        placed
    }

    fn place_one(&self, from: &Path, to: &VaultPath) -> Result<()> {
        if !to.is_followed() || to.is_config() {
            return Err(Error::Reserved(to.clone()));
        }
        self.vault.check_writable(to)?;
        let located = self.vault.inner.locate(to)?;
        self.vault.create_parent(to)?;
        rename_exclusive(from, &located.location)
            .map_err(|error| Error::at(&located.path, &located.location, error))
    }
}

impl Drop for Arrivals {
    fn drop(&mut self) {
        if let Err(error) = cache::remove(&self.folder, &self.lock) {
            log::warn!("could not remove {}: {error}", self.folder.display());
        }
    }
}
