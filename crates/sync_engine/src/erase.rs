//! Removes the versions that the server keeps of a deleted file.

use std::sync::LazyLock;

use sync::{ContentHash, SyncPath, wire::RemoteFile};
use sync_client::{Error, VaultFiles};

/// No device syncs a file with this name, so only the server ever sees it. It is next to the file,
/// where the access is the same, and has a name that hardly any folder holds, because an app that
/// repeats the rename on its own disk would lose a file.
const CARRIER: &str = "Thumbs.db";
const ERASED: &[u8] = b"The versions of this file were removed.\n";

static ERASED_HASH: LazyLock<ContentHash> = LazyLock::new(|| ContentHash::of(ERASED));

/// Whether this is what erasing leaves behind.
pub(crate) fn is_trace(checksum: Option<ContentHash>) -> bool {
    checksum == Some(*ERASED_HASH)
}

/// Whether nothing but the trace of an erased file is there.
pub(crate) fn is_erased(file: &RemoteFile) -> bool {
    is_trace(file.checksum)
}

/// Whether a file is there for the devices.
pub(crate) fn is_live(file: &RemoteFile) -> bool {
    !file.deleted && !is_erased(file)
}

fn carrier(path: &SyncPath) -> Option<SyncPath> {
    let name = path.as_str().rsplit('/').next()?;
    let folder = path.as_str().strip_suffix(name)?;
    format!("{folder}{CARRIER}").parse().ok()
}

/// Removes what an interrupted try left behind.
fn drop_carrier(files: &VaultFiles, path: &SyncPath) -> Result<(), Error> {
    let carrier = carrier(path).ok_or(Error::NotFound)?;
    match files.info(&carrier)? {
        Some(file) if !file.deleted && is_erased(&file) => {
            files.delete(&carrier, Some(file.version))
        }
        _ => Ok(()),
    }
}

/// Removes every version of a deleted file. Returns `false`, without a change, for a file that
/// exists.
///
/// The server has no request for it, but it forgets the versions of a deleted file when another one
/// takes its name. It can stop at any point and start again.
pub(crate) fn erase(files: &VaultFiles, path: &SyncPath) -> Result<bool, Error> {
    let Some(file) = files.info(path)? else {
        return Ok(true);
    };
    if !file.deleted {
        if !is_erased(&file) {
            drop_carrier(files, path)?;
            return Ok(false);
        }
        files.delete(path, Some(file.version))?;
        return Ok(true);
    }
    if is_erased(&file) || files.history(path)?.is_empty() {
        return Ok(true);
    }
    let carrier = carrier(path).ok_or(Error::NotFound)?;
    let base = files.info(&carrier)?.map_or(0, |file| file.version);
    let sent = files.upload(&carrier, ERASED, Some(base))?;
    let taken = match files.rename(&carrier, path, None) {
        Ok(taken) => taken,
        Err(error) => {
            if let Err(error) = files.delete(&carrier, Some(sent.version)) {
                log::warn!("a file that no device shows stays on the server for now: {error}");
            }
            return Err(error);
        }
    };
    files.delete(path, Some(taken.version))?;
    Ok(true)
}
