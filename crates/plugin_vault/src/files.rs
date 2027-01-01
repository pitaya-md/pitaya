//! What plugins read and write of the vault. This is the one place where the paths of plugins
//! become paths of the vault.

use std::{
    hash::{DefaultHasher, Hasher},
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use parking_lot::RwLock;
use plugin_host::{
    Contents, EntryKind, FileTimes, HostError, HostResult, PluginId, VaultChange, VaultEntry,
    VaultPath, WriteMode,
};
use rustc_hash::FxHashMap;
use vault::{Change, FileStamp, Vault};

/// How often a write starts again when another program changes the file meanwhile.
const ATTEMPTS: usize = 3;

/// The files of a vault, as plugins see them.
pub struct Files {
    vault: Vault,
    /// Plugins find their own files in one folder, wherever they are installed.
    homes: RwLock<FxHashMap<PluginId, vault::VaultPath>>,
}

impl Files {
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            homes: RwLock::default(),
        }
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    pub fn set_home(&self, plugin: PluginId, folder: vault::VaultPath) {
        self.homes.write().insert(plugin, folder);
    }

    pub fn locate(&self, path: &VaultPath) -> HostResult<vault::VaultPath> {
        if path.is_config() {
            for (plugin, home) in self.homes.read().iter() {
                let folder = VaultPath::of_plugin(plugin);
                if path.starts_with(&folder) {
                    let below = path.as_str()[folder.as_str().len()..].trim_start_matches('/');
                    return home.resolve(below).map_err(invalid);
                }
            }
        }
        if path.is_root() {
            return Ok(vault::VaultPath::root());
        }
        vault::VaultPath::parse(path.as_str()).map_err(invalid)
    }

    pub fn entries(&self) -> Vec<VaultEntry> {
        let files = self.vault.snapshot();
        files.entries().filter_map(entry).collect()
    }

    pub fn read(&self, path: &VaultPath) -> HostResult<Vec<u8>> {
        let blob = self.vault.read_bytes(&self.locate(path)?);
        Ok(blob.map_err(|error| failure(path, error))?.bytes)
    }

    /// Must not run while an open note of the app holds unsaved text for `path`.
    pub fn write(
        &self,
        path: &VaultPath,
        contents: &Contents,
        mode: WriteMode,
        times: FileTimes,
    ) -> HostResult<()> {
        let location = self.locate(path)?;
        let bytes = match contents {
            Contents::Text(text) => text.as_bytes(),
            Contents::Binary(bytes) => bytes,
        };
        let created = times.ctime.map(system_time).transpose()?;
        let modified = times.mtime.map(system_time).transpose()?;
        let times = |content: &[u8]| vault::FileTimes {
            created,
            modified: modified.map(|modified| modified + mark(content)),
        };
        for _ in 0..ATTEMPTS {
            let written = match (self.vault.read_bytes(&location), mode) {
                (Ok(_), WriteMode::Create) => return Err(HostError::AlreadyExists(path.clone())),
                (Ok(current), WriteMode::Append) => {
                    let mut whole = current.bytes;
                    whole.extend_from_slice(bytes);
                    self.vault
                        .replace_with(&location, current.revision, &whole, times(&whole))
                }
                (Ok(current), WriteMode::Replace | WriteMode::Upsert) => {
                    self.vault
                        .replace_with(&location, current.revision, bytes, times(bytes))
                }
                (
                    Err(vault::Error::NotFound(_)),
                    WriteMode::Create | WriteMode::Upsert | WriteMode::Append,
                ) => self.vault.create_with(&location, bytes, times(bytes)),
                (Err(error), _) => return Err(failure(path, error)),
            };
            match written {
                Ok(_) => return Ok(()),
                Err(vault::Error::Conflict { .. } | vault::Error::NotFound(_)) => {}
                Err(vault::Error::AlreadyExists(_)) if mode != WriteMode::Create => {}
                Err(error) => return Err(failure(path, error)),
            }
        }
        Err(HostError::Conflict)
    }

    /// The text of a note, or `None` when `path` has none that a plugin reads as one.
    pub fn text(&self, path: &VaultPath) -> HostResult<Option<Arc<str>>> {
        if path.is_config() || !path.name().to_ascii_lowercase().ends_with(".md") {
            return Ok(None);
        }
        match self.vault.read(&self.locate(path)?) {
            Ok(note) => Ok(Some(note.text)),
            Err(vault::Error::NotFound(_) | vault::Error::NotUtf8(_)) => Ok(None),
            Err(error) => Err(failure(path, error)),
        }
    }

    /// An error when `path` is a folder with something in it that git runs.
    pub fn check_movable(&self, path: &VaultPath) -> HostResult<()> {
        let is_folder = |entry: &VaultEntry| matches!(entry.kind, EntryKind::Folder);
        let mut folders: Vec<_> = self.stat(path)?.into_iter().filter(is_folder).collect();
        while let Some(folder) = folders.pop() {
            let entries = self.list(&folder.path)?;
            if let Some(found) = entries.iter().find(|entry| entry.path.is_run_by_git()) {
                return Err(HostError::RunByGit(found.path.clone()));
            }
            folders.extend(entries.into_iter().filter(is_folder));
        }
        Ok(())
    }

    pub fn create_folder(&self, path: &VaultPath) -> HostResult<()> {
        let created = self.vault.create_folder(&self.locate(path)?);
        created.map_err(|error| failure(path, error))
    }

    /// Where a picture that a plugin shows is on the disk.
    pub fn location(&self, path: &VaultPath) -> HostResult<PathBuf> {
        let location = self.vault.locate(&self.locate(path)?);
        location.map_err(|error| failure(path, error))
    }

    /// One file or folder on the disk, whether the vault lists it or not.
    pub fn stat(&self, path: &VaultPath) -> HostResult<Option<VaultEntry>> {
        match self.vault.stat(&self.locate(path)?) {
            Ok(found) => Ok(Some(entry_at(path.clone(), &found))),
            Err(vault::Error::NotFound(_)) => Ok(None),
            Err(error) => Err(failure(path, error)),
        }
    }

    pub fn list(&self, path: &VaultPath) -> HostResult<Vec<VaultEntry>> {
        let entries = self.vault.list(&self.locate(path)?);
        let entries = entries.map_err(|error| failure(path, error))?;
        let entries = entries.iter().filter_map(|entry| {
            let child = path.join(entry.name()).ok()?;
            Some(entry_at(child, entry))
        });
        Ok(entries.collect())
    }
}

fn invalid(error: vault::PathError) -> HostError {
    HostError::Invalid(error.to_string())
}

pub fn failure(path: &VaultPath, error: vault::Error) -> HostError {
    match error {
        vault::Error::NotFound(_) => HostError::NotFound(path.clone()),
        vault::Error::AlreadyExists(_) => HostError::AlreadyExists(path.clone()),
        vault::Error::Reserved(_) => HostError::Protected(path.clone()),
        vault::Error::Conflict { .. } => HostError::Conflict,
        error => HostError::Failed(error.to_string()),
    }
}

fn milliseconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

fn system_time(milliseconds: u64) -> HostResult<SystemTime> {
    let time = UNIX_EPOCH.checked_add(Duration::from_millis(milliseconds));
    time.ok_or_else(|| HostError::Invalid(format!("{milliseconds} is not a time")))
}

/// A part of a millisecond that depends on the content. The index and sync take a file with the same
/// size and time for unchanged, and plugins, which count in whole milliseconds, can repeat a time.
fn mark(content: &[u8]) -> Duration {
    let mut hasher = DefaultHasher::new();
    hasher.write(content);
    Duration::from_nanos(hasher.finish() % 1_000_000)
}

/// A path of the vault as plugins write it. The vault has names on disk that plugins cannot use,
/// such as those with a backslash.
pub fn plugin_path(path: &vault::VaultPath) -> Option<VaultPath> {
    VaultPath::parse(path.as_str()).ok()
}

fn entry(entry: &vault::Entry) -> Option<VaultEntry> {
    Some(entry_at(plugin_path(entry.path())?, entry))
}

fn entry_at(path: VaultPath, entry: &vault::Entry) -> VaultEntry {
    match entry.stamp() {
        Some(FileStamp {
            size,
            modified,
            created,
            ..
        }) => {
            let mtime = milliseconds(*modified);
            VaultEntry {
                path,
                kind: EntryKind::File,
                ctime: created.map_or(mtime, milliseconds),
                mtime,
                size: *size,
            }
        }
        None => VaultEntry {
            path,
            kind: EntryKind::Folder,
            ctime: 0,
            mtime: 0,
            size: 0,
        },
    }
}

/// What plugins learn about a change of the vault. `files` is the vault after it.
pub fn vault_change(change: &Change, files: &vault::Snapshot) -> Option<VaultChange> {
    Some(match change {
        Change::Added(added) => VaultChange::Created {
            entry: entry(added)?,
        },
        Change::Modified { entry: changed, .. } => VaultChange::Modified {
            entry: entry(changed)?,
        },
        Change::Removed(removed) => VaultChange::Deleted {
            path: plugin_path(removed.path())?,
        },
        Change::Renamed { from, to } => VaultChange::Renamed {
            from: plugin_path(from)?,
            entry: entry(files.entry(to)?)?,
        },
    })
}
