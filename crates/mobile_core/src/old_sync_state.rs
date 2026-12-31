//! The sync state of the app from before this core. It was outside the vault, and the engine learns
//! from it which versions to merge from. What was deleted but not sent is only in there.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rusqlite::Connection;
use rustc_hash::FxHashSet;
use sync::{ContentHash, PathMap, SyncPath, SyncRules};
use sync_client::{Error as ServerError, VaultFiles};
use vault::{Vault, VaultPath};

const NEW_PLACE: &str = ".pitaya/sync.db";
const VERSION: i64 = 4;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error("the sync state of an earlier version of the app cannot be read: {0}")]
    State(#[from] rusqlite::Error),
    #[error("the sync state of an earlier version of the app cannot be moved: {0}")]
    File(#[from] io::Error),
}

/// Deletes on the server what was deleted here, unless it changed there since, and gives the state
/// to the engine. After an error it can start again. Call it before the engine opens the vault.
pub fn take(old: &Path, vault: &Vault, files: &VaultFiles, rules: &SyncRules) -> Result<(), Error> {
    if !old.exists() {
        return Ok(());
    }
    let new = vault.location().join(NEW_PLACE);
    if !new.exists() {
        match read(old) {
            Ok(Some(state)) => {
                state.send_deletions(vault, files, rules)?;
                let unfinished = new.with_extension("db-new");
                fs::copy(old, &unfinished)?;
                fs::rename(unfinished, new)?;
            }
            Ok(None) => {}
            Err(error) => {
                log::warn!(
                    "the earlier sync state is set aside, because it cannot be read: {error}"
                );
                return for_each_file(old, |file, suffix| {
                    fs::rename(file, with_suffix(old, &format!(".unreadable{suffix}")))
                });
            }
        }
    }
    for_each_file(old, |file, _| fs::remove_file(file))
}

fn for_each_file(old: &Path, act: impl Fn(&Path, &str) -> io::Result<()>) -> Result<(), Error> {
    for suffix in ["", "-wal", "-shm"] {
        match act(&with_suffix(old, suffix), suffix) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut path = path.as_os_str().to_owned();
    path.push(suffix);
    path.into()
}

struct OldState {
    /// The files that were in sync, with the text that the server had.
    known: PathMap<Option<ContentHash>>,
    /// What waited to be deleted, also as the old name of a renamed file.
    deleted: FxHashSet<SyncPath>,
}

/// `None` for a state that no released version of the app made.
fn read(location: &Path) -> rusqlite::Result<Option<OldState>> {
    let connection = Connection::open(location)?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version != VERSION {
        return Ok(None);
    }
    let known = connection
        .prepare("SELECT filePath, ancestorHash FROM fileState WHERE serverVersion IS NOT NULL")?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .filter_map(|row| {
            row.map(|(path, hash)| Some((path.parse().ok()?, hash.and_then(|it| it.parse().ok()))))
                .transpose()
        })
        .collect::<rusqlite::Result<_>>()?;
    let deleted = connection
        .prepare(
            "SELECT CASE opType WHEN 'renameRemote' THEN json_extract(op, '$.oldPath')
                 ELSE json_extract(op, '$.path') END
             FROM queue WHERE opType IN ('deleteRemote', 'renameRemote')",
        )?
        .query_map([], |row| row.get::<_, Option<String>>(0))?
        .filter_map(|path| path.map(|path| path?.parse().ok()).transpose())
        .collect::<rusqlite::Result<_>>()?;
    // So that the file alone has everything when it moves.
    connection.pragma_update(None, "journal_mode", "DELETE")?;
    Ok(Some(OldState { known, deleted }))
}

impl OldState {
    fn send_deletions(
        &self,
        vault: &Vault,
        files: &VaultFiles,
        rules: &SyncRules,
    ) -> Result<(), Error> {
        let is_gone = |path: &SyncPath| {
            VaultPath::parse(path.as_str()).is_ok_and(|path| {
                matches!(vault.stat(&path), Err(vault::Error::NotFound(_))) && vault.is_present()
            })
        };
        // A folder without any of its files was emptied by something else than the person.
        let has_files = self.known.keys().any(|path| !is_gone(path));
        let gone: FxHashSet<_> = self
            .known
            .keys()
            .filter(|path| has_files || self.deleted.contains(*path))
            .filter(|path| !rules.ignores_file(path.as_str()) && is_gone(path))
            .collect();
        if gone.is_empty() {
            return Ok(());
        }
        for file in files.list()?.files.items {
            let is_unchanged =
                file.checksum.is_some() && self.known.get(&file.path) == Some(&file.checksum);
            if !gone.contains(&file.path) || !is_unchanged {
                continue;
            }
            match files.delete(&file.path, Some(file.version)) {
                Ok(()) => {}
                Err(error) if error.is_temporary() => return Err(error.into()),
                Err(error) => log::warn!("a deletion from before does not arrive: {error}"),
            }
        }
        Ok(())
    }
}
