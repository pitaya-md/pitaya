use std::{
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::{
    Installation, UpdateError, Version, download::hexadecimal, installation::version_beside,
    source::Package,
};

const PREPARED: &str = "prepared";
const NOTES: &str = "notes.md";
const FAILURE: &str = "failure";

/// Everything that updates of one app leave on the disk: a folder for each version, and what waits
/// next to the app.
pub(crate) struct Staging {
    pub installation: Installation,
    folder: PathBuf,
}

/// The right to change the files of [`Staging`] and the app itself. The system takes it back when
/// the process ends, however that happens.
#[derive(Debug)]
pub(crate) struct Turn(#[expect(dead_code, reason = "holds the lock")] File);

impl Staging {
    /// Makes a place of its own in `folder`. Copies of the app at different places do not share it.
    pub fn new(folder: &Path, installation: Installation) -> Self {
        let app = Sha256::digest(installation.app().as_os_str().as_encoded_bytes());
        Self {
            folder: folder.join("updates").join(hexadecimal(&app[..8])),
            installation,
        }
    }

    pub fn take_turn(&self) -> Result<Turn, UpdateError> {
        let lock = self.lock()?;
        match lock.try_lock() {
            Ok(()) => Ok(Turn(lock)),
            Err(TryLockError::WouldBlock) => Err(UpdateError::Busy),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// The lock is on the folder of the app, because processes with different folders for their own
    /// files can still replace the same app.
    #[cfg(not(windows))]
    fn lock(&self) -> io::Result<File> {
        let app = self.installation.app();
        File::open(app.parent().unwrap_or(app))
    }

    /// Windows has no locks on folders. The app and its files belong to the same user there.
    #[cfg(windows)]
    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        File::create(self.folder.join("lock"))
    }

    /// Makes the folder of a version.
    pub fn folder(&self, version: &Version) -> io::Result<PathBuf> {
        let folder = self.folder.join(version.to_string());
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    /// Whether the same package waits next to the app already.
    pub fn is_prepared(&self, version: &Version, package: &Package) -> bool {
        let digest = fs::read_to_string(self.mark(version));
        let is_same = digest.is_ok_and(|digest| digest == package.sha256);
        is_same && self.installation.waiting_place(version).exists()
    }

    pub fn mark_prepared(&self, version: &Version, package: &Package) -> io::Result<()> {
        fs::write(self.mark(version), &package.sha256)
    }

    /// After the versions traded places, the old one is where the new one was.
    pub fn unmark_prepared(&self, version: &Version) -> io::Result<()> {
        fs::remove_file(self.mark(version))
    }

    fn mark(&self, version: &Version) -> PathBuf {
        self.folder.join(version.to_string()).join(PREPARED)
    }

    pub fn keep_notes(&self, version: &Version, notes: &str) -> io::Result<()> {
        fs::write(self.folder(version)?.join(NOTES), notes)
    }

    pub fn notes(&self, version: &Version) -> Option<String> {
        fs::read_to_string(self.folder.join(version.to_string()).join(NOTES)).ok()
    }

    pub fn keep_failure(&self, version: &Version, problem: &str) -> io::Result<()> {
        fs::write(self.folder(version)?.join(FAILURE), problem)
    }

    pub fn failure(&self, version: &Version) -> Option<String> {
        fs::read_to_string(self.folder.join(version.to_string()).join(FAILURE)).ok()
    }

    pub fn newest_after(&self, current: &Version) -> Option<Version> {
        let versions = names_in(&self.folder).into_iter();
        let versions = versions.filter_map(|name| version_of(&name));
        versions.filter(|version| version > current).max()
    }

    /// Removes the files of all versions but one. What has another name than updates give stays.
    pub fn clean_up(&self, kept: Option<&Version>, _: &Turn) {
        let is_old = |version: Option<Version>| version.is_some() && version.as_ref() != kept;
        for name in names_in(&self.folder) {
            if is_old(version_of(&name)) {
                remove(&self.folder.join(name));
            }
        }
        let app = self.installation.app();
        let beside = app.parent().unwrap_or(app);
        for name in names_in(beside) {
            if is_old(version_beside(app, &name)) {
                remove(&beside.join(name));
            }
        }
    }
}

fn version_of(name: &str) -> Option<Version> {
    let version: Version = name.parse().ok()?;
    (version.to_string() == name).then_some(version)
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::warn!("could not look into {}: {error}", folder.display());
            }
            return Vec::new();
        }
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    names.collect()
}

/// A link is removed, and not what it leads to.
fn remove(path: &Path) {
    let removed = match path.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    if let Err(error) = removed {
        log::warn!("could not remove {}: {error}", path.display());
    }
}
