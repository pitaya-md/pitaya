use indexmap::{IndexMap, IndexSet};
use rustc_hash::{FxBuildHasher, FxHashSet};

use crate::{
    Access, ContentHash, DeviceId, SyncPath, SyncRules, UserId,
    wire::{RemoteChange, RemoteChangeKind, RemoteFile},
};

pub type PathMap<V> = IndexMap<SyncPath, V, FxBuildHasher>;
pub type PathSet = IndexSet<SyncPath, FxBuildHasher>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatus {
    Synced,
    Conflict,
}

/// What the last sync left behind for one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileState {
    pub local_hash: Option<ContentHash>,
    pub ancestor_hash: Option<ContentHash>,
    pub local_mtime_ms: Option<i64>,
    pub local_size: Option<u64>,
    pub server_version: Option<u64>,
    pub status: SyncStatus,
}

/// A file as it is on disk now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalFile {
    pub hash: ContentHash,
    pub mtime_ms: i64,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncOp {
    Download { path: SyncPath, version: u64 },
    DeleteLocal { path: SyncPath },
    DeleteRemote { path: SyncPath },
    Upload { path: SyncPath },
    RenameLocal { from: SyncPath, to: SyncPath },
}

impl SyncOp {
    fn order(&self) -> u8 {
        match self {
            Self::Download { .. } => 0,
            Self::DeleteLocal { .. } | Self::RenameLocal { .. } => 1,
            Self::DeleteRemote { .. } => 2,
            Self::Upload { .. } => 3,
        }
    }
}

/// A file whose content already matches the server, so only its recorded state changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettledFile {
    pub path: SyncPath,
    pub file: LocalFile,
    pub version: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncPlan {
    pub ops: Vec<SyncOp>,
    pub settled: Vec<SettledFile>,
    /// New local files the user may not upload.
    pub read_only: Vec<SyncPath>,
    /// Files that the server stores under a path that is not NFC. They do not sync until the server
    /// has an NFC path for them.
    pub decomposed_remote: Vec<SyncPath>,
    /// The NFC paths of those files. The disk side is always NFC, so a local file here belongs to
    /// the decomposed one on the server, and uploading it would create a second note.
    pub held: PathSet,
}

/// Compares the live files on the server with the files on disk. Downloads also stand for "both
/// sides changed", because the merge happens after the download.
pub fn plan_full_sync(
    remote_files: &[RemoteFile],
    states: &PathMap<FileState>,
    local_files: &PathMap<LocalFile>,
    rules: &SyncRules,
    access: &Access,
) -> SyncPlan {
    let mut plan = SyncPlan::default();
    let mut remote_paths = FxHashSet::with_capacity_and_hasher(remote_files.len(), FxBuildHasher);

    for remote in remote_files {
        let path = &remote.path;
        remote_paths.insert(path);
        let state = states.get(path);
        if rules.ignores_file(path.as_str()) || !access.can_read(path) {
            continue;
        }
        if let Some(composed) = path.recomposed() {
            plan.decomposed_remote.push(path.clone());
            plan.held.insert(composed);
            continue;
        }
        if state.is_some_and(FileState::is_conflict) {
            continue;
        }
        let download = || SyncOp::Download {
            path: path.clone(),
            version: remote.version,
        };
        let Some(local) = local_files.get(path) else {
            let was_deleted_here = remote.checksum.is_some()
                && state.is_some_and(|state| state.ancestor_hash == remote.checksum);
            plan.ops
                .push(if was_deleted_here && access.can_write(path) {
                    SyncOp::DeleteRemote { path: path.clone() }
                } else {
                    download()
                });
            continue;
        };
        if Some(local.hash) == remote.checksum {
            if !state.is_some_and(|state| state.records(local, remote.version)) {
                plan.settled.push(SettledFile {
                    path: path.clone(),
                    file: *local,
                    version: remote.version,
                });
            }
            continue;
        }
        let only_local_changed = state.is_some_and(|state| {
            state.ancestor_hash != Some(local.hash) && state.ancestor_hash == remote.checksum
        });
        plan.ops
            .push(if only_local_changed && access.can_write(path) {
                SyncOp::Upload { path: path.clone() }
            } else {
                download()
            });
    }

    plan.held.retain(|path| !remote_paths.contains(path));
    for (path, local) in local_files {
        let state = states.get(path);
        if remote_paths.contains(path)
            || plan.held.contains(path)
            || rules.ignores_file(path.as_str())
            || state.is_some_and(FileState::is_conflict)
            || !access.can_read(path)
        {
            continue;
        }
        if state.is_some_and(|state| state.local_hash == Some(local.hash)) {
            plan.ops.push(SyncOp::DeleteLocal { path: path.clone() });
        } else if access.can_write(path) {
            plan.ops.push(SyncOp::Upload { path: path.clone() });
        } else {
            plan.read_only.push(path.clone());
        }
    }

    plan.ops.sort_by_key(SyncOp::order);
    plan
}

impl FileState {
    fn is_conflict(&self) -> bool {
        self.status == SyncStatus::Conflict
    }

    fn records(&self, local: &LocalFile, version: u64) -> bool {
        self.local_hash == Some(local.hash)
            && self.server_version == Some(version)
            && self.local_mtime_ms == Some(local.mtime_ms)
            && self.local_size == Some(local.size)
    }
}

/// Who created and last edited a note, as far as one change tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteAuthorship {
    pub created_at: Option<String>,
    pub created_by: Option<UserId>,
    pub last_edited_at: Option<String>,
    pub last_edited_by: Option<UserId>,
    pub last_device_id: Option<DeviceId>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedChange {
    pub op: SyncOp,
    pub authorship: Option<NoteAuthorship>,
}

/// Returns `None` for changes this device made, ignored files, unknown kinds of change and files
/// that the server stores under a path that is not NFC. Unless such a file was deleted, its
/// `SyncPath::recomposed` path joins `SyncPlan::held`.
pub fn plan_remote_change(
    change: &RemoteChange,
    own_device: &DeviceId,
    rules: &SyncRules,
) -> Option<PlannedChange> {
    if change.device_id.as_ref() == Some(own_device)
        || rules.ignores_file(change.path.as_str())
        || change.path.recomposed().is_some()
    {
        return None;
    }
    let path = change.path.clone();
    let op = match &change.kind {
        RemoteChangeKind::Deleted => {
            return Some(PlannedChange {
                op: SyncOp::DeleteLocal { path },
                authorship: None,
            });
        }
        RemoteChangeKind::Renamed { from: Some(from) } if from.recomposed().is_none() => {
            SyncOp::RenameLocal {
                from: from.clone(),
                to: path,
            }
        }
        RemoteChangeKind::Created
        | RemoteChangeKind::Updated
        | RemoteChangeKind::Renamed { .. } => SyncOp::Download {
            path,
            version: change.version,
        },
        RemoteChangeKind::Unknown => return None,
    };
    let is_new = change.kind == RemoteChangeKind::Created;
    Some(PlannedChange {
        op,
        authorship: Some(NoteAuthorship {
            created_at: change.created_at.clone().filter(|_| is_new),
            created_by: change.actor_id.clone().filter(|_| is_new),
            last_edited_at: change.created_at.clone(),
            last_edited_by: change.actor_id.clone(),
            last_device_id: change.device_id.clone(),
        }),
    })
}
