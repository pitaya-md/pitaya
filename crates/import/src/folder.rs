use std::{
    collections::HashSet,
    fs::{self, File, FileTimes},
    io,
    path::{Path, PathBuf},
};

use notes_index::{IncomingError, in_parallel};
use vault::{Vault, VaultPath};

use crate::{LeftOut, LeftOutReason, Progress};

#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    #[error("the import was cancelled")]
    Cancelled,
    #[error(
        "the archive holds far more than its size allows, so it is damaged or not safe to open"
    )]
    TooLarge,
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Links(#[from] IncomingError),
    #[error("could not write {}: {source}", .location.display())]
    Write {
        location: PathBuf,
        source: io::Error,
    },
}

impl ImportError {
    pub fn write(location: &Path, source: io::Error) -> Self {
        Self::Write {
            location: location.to_owned(),
            source,
        }
    }
}

/// A file that comes into the vault.
pub trait Incoming: Sync {
    /// The path in the new folder.
    fn path(&self) -> &VaultPath;
}

/// What [`fill_folder`] did.
#[derive(Debug)]
pub struct Filled<T> {
    /// What `write` answered for each file that came.
    pub written: Vec<T>,
    pub left_out: Vec<LeftOut>,
}

/// Writes `files` into the new folder `folder` of `vault`. The folder appears when everything is in
/// it, and not at all when this fails or is cancelled.
///
/// `folders` are all folders inside the new one, also those that only hold files: each is there before
/// the first file is written. `write` puts one file at a location where nothing is yet, on many threads
/// at once. It answers a reason when that file cannot come, which does not stop the others.
pub fn fill_folder<F: Incoming, T: Send>(
    vault: &Vault,
    folder: &VaultPath,
    folders: &[VaultPath],
    files: &[F],
    progress: &Progress,
    write: impl Fn(&F, &Path) -> Result<Result<T, LeftOutReason>, ImportError> + Sync,
) -> Result<Filled<T>, ImportError> {
    vault.import_folder(folder, |target| {
        for folder in folders {
            let location = target.join(folder.as_str());
            fs::create_dir_all(&location)
                .map_err(|source| ImportError::write(&location, source))?;
        }
        let write = |file: &&F| {
            progress.check()?;
            let location = target.join(file.path().as_str());
            let written = match fs::symlink_metadata(&location) {
                Ok(_) => Ok(Err(LeftOutReason::DuplicateName)),
                Err(_) => write(file, &location),
            };
            progress.advance();
            // The others stop too.
            let written = written.inspect_err(|_| progress.cancel())?;
            Ok(written.map_err(|reason| LeftOut {
                path: file.path().as_str().to_owned(),
                reason,
            }))
        };
        let (files, same_names) = split_same_names(files);
        let mut results = in_parallel(&files, write);
        results.extend(same_names.iter().map(write));
        let failure = results.iter().position(
            |result| matches!(result, Err(error) if !matches!(error, ImportError::Cancelled)),
        );
        if let Some(failure) = failure {
            results.swap(0, failure);
        }
        let mut filled = Filled {
            written: Vec::with_capacity(results.len()),
            left_out: Vec::new(),
        };
        for result in results {
            match result? {
                Ok(written) => filled.written.push(written),
                Err(left_out) => filled.left_out.push(left_out),
            }
        }
        progress.check()?;
        Ok(filled)
    })
}

/// Files whose names differ only in case come last and one by one, because there is room for only
/// one of them where the disk ignores case.
fn split_same_names<F: Incoming>(files: &[F]) -> (Vec<&F>, Vec<&F>) {
    let mut names = HashSet::new();
    let is_first = |file: &&F| names.insert(file.path().as_str().to_lowercase());
    files.iter().partition(is_first)
}

/// Notes that sort by date keep their order.
pub fn keep_times(original: &Path, copy: &Path) {
    let keep = || {
        let metadata = fs::metadata(original)?;
        let times = FileTimes::new().set_modified(metadata.modified()?);
        #[cfg(target_vendor = "apple")]
        let times = std::os::darwin::fs::FileTimesExt::set_created(times, metadata.created()?);
        #[cfg(windows)]
        let times = std::os::windows::fs::FileTimesExt::set_created(times, metadata.created()?);
        File::options().write(true).open(copy)?.set_times(times)
    };
    let kept: io::Result<()> = keep();
    if let Err(error) = kept {
        log::warn!("could not keep the times of {}: {error}", copy.display());
    }
}
