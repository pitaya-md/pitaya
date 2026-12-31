use std::{
    cmp::Reverse,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    thread,
};

use rustc_hash::FxHashSet;
use sync::{
    SyncPath,
    wire::{FileVersion, HistoryUsage, RemoteFile},
};
use sync_client::{AgentChangedNote, Error, RunStart, VaultFiles};
use vault::VaultPath;

use crate::{
    agent_undo::Run,
    erase::{erase, is_trace},
    local::sync_path,
};

/// Deleted files whose versions are asked for, the latest first, and how many at once.
const CHECKED: usize = 400;
const CHECKS_AT_ONCE: usize = 8;

/// The versions of the files that the server keeps. It asks the server itself, beside the engine.
#[derive(Clone)]
pub struct ServerHistory {
    files: VaultFiles,
}

impl ServerHistory {
    pub fn new(files: VaultFiles) -> Self {
        Self { files }
    }

    /// Empty for a file that the server never had.
    pub fn versions(&self, file: &VaultPath) -> Result<Vec<FileVersion>, Error> {
        let Some(path) = sync_path(file) else {
            return Ok(Vec::new());
        };
        let mut versions = match self.files.history(&path) {
            Err(Error::NotFound) => Vec::new(),
            versions => versions?,
        };
        versions.retain(|version| !version.is_purged && !is_trace(version.checksum));
        Ok(versions)
    }

    /// How large the files are that exist on the server, without their earlier versions.
    pub fn sizes(&self) -> Result<Vec<(SyncPath, u64)>, Error> {
        let files = self.files.list()?.files.items.into_iter();
        Ok(files
            .filter_map(|file| Some((file.path, file.size?)))
            .collect())
    }

    /// Nothing on a server that cannot clean up.
    pub fn usage(&self) -> Result<Option<HistoryUsage>, Error> {
        match self.files.client().capabilities()?.history_cleanup {
            true => self.files.history_usage().map(Some),
            false => Ok(None),
        }
    }

    /// Removes the earlier versions and the deleted files that `usage` counted, for good. After an
    /// error it can start again. Returns how many bytes it freed.
    pub fn clean_up(&self, usage: &HistoryUsage) -> Result<u64, Error> {
        let mut freed = 0;
        loop {
            let cleaned = self.files.clean_history(&usage.as_of)?;
            freed += cleaned.freed_bytes;
            if !cleaned.has_more {
                return Ok(freed);
            }
        }
    }

    /// The files that exist no more, on the server or here. A file whose content another one still
    /// has is not among them, and neither is one without versions, because the server keeps the old
    /// name of a renamed file as deleted.
    pub fn deleted(&self) -> Result<Vec<(VaultPath, RemoteFile)>, Error> {
        let files = self.files.list_with_deleted()?.files;
        for rejected in &files.rejected {
            log::warn!(
                "left out {:?} of the list: {}",
                rejected.key,
                rejected.reason
            );
        }
        let (deleted, live): (Vec<_>, Vec<_>) =
            files.items.into_iter().partition(|file| file.deleted);
        let deleted = deleted.into_iter().filter(|file| !is_trace(file.checksum));
        let kept: FxHashSet<_> = live.iter().filter_map(|file| file.checksum).collect();
        let is_lost = |file: &RemoteFile| file.checksum.is_none_or(|hash| !kept.contains(&hash));
        let deleted = deleted.filter(is_lost).filter_map(|file| {
            let path = VaultPath::parse(file.path.as_str()).ok()?;
            (path.is_followed() && !path.is_config()).then_some((path, file))
        });
        let mut deleted: Vec<_> = deleted.collect();
        deleted.sort_by(|(_, left), (_, right)| {
            Reverse(&left.updated_at).cmp(&Reverse(&right.updated_at))
        });
        let has_versions = self.have_versions(&deleted[..deleted.len().min(CHECKED)]);
        let mut index = 0;
        deleted.retain(|_| {
            index += 1;
            has_versions.get(index - 1).copied().unwrap_or(true)
        });
        Ok(deleted)
    }

    /// A file counts as having versions when the server does not say. Once it no longer answers, the
    /// rest is not asked for.
    fn have_versions(&self, files: &[(VaultPath, RemoteFile)]) -> Vec<bool> {
        let next = AtomicUsize::new(0);
        let is_silent = AtomicBool::new(false);
        let check = || {
            let mut without = Vec::new();
            while !is_silent.load(Ordering::Relaxed) {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some((path, _)) = files.get(index) else {
                    break;
                };
                match self.versions(path) {
                    Ok(versions) if versions.is_empty() => without.push(index),
                    Ok(_) => {}
                    Err(error) => {
                        log::warn!(
                            "cannot tell which versions of {path:?} the server has: {error}"
                        );
                        is_silent.fetch_or(error.is_temporary(), Ordering::Relaxed);
                    }
                }
            }
            without
        };
        let mut have = vec![true; files.len()];
        thread::scope(|scope| {
            let workers: Vec<_> = (0..CHECKS_AT_ONCE.min(files.len()))
                .map(|_| scope.spawn(check))
                .collect();
            for worker in workers {
                let without = worker
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
                for index in without {
                    have[index] = false;
                }
            }
        });
        have
    }

    /// What an agent wrote in the vault, also when its access has ended.
    pub fn agent_changes(&self, access: &str) -> Result<Vec<AgentChangedNote>, Error> {
        let mut notes = self
            .files
            .client()
            .agent_changes(self.files.vault(), access)?;
        notes.sort_by_key(|note| Reverse(note.changed_at));
        Ok(notes)
    }

    /// The texts around each run of an agent, the newest first. Nothing when one of them is missing,
    /// and then a person has to look at the note.
    pub fn agent_runs(&self, note: &AgentChangedNote) -> Result<Option<Vec<Run>>, Error> {
        let read = |version| match self.files.download(&note.path, Some(version)) {
            Ok(content) if content.version == version => Ok(Some(content.bytes)),
            Ok(_) | Err(Error::NotFound) => Ok(None),
            Err(error) => Err(error),
        };
        let mut runs = Vec::new();
        for run in &note.runs {
            let before = match run.start {
                RunStart::Unknown => return Ok(None),
                RunStart::Created => None,
                RunStart::After(version) => match read(version)? {
                    None => return Ok(None),
                    text => text,
                },
            };
            let Some(last) = read(run.last_version)? else {
                return Ok(None);
            };
            runs.push(Run { before, last });
        }
        Ok(Some(runs))
    }

    /// The last content of a file, whether it is deleted or not.
    pub fn read_latest(&self, file: &VaultPath) -> Result<Vec<u8>, Error> {
        let versions = self.versions(file)?.into_iter();
        let latest = versions.map(|version| version.version).max();
        self.read(file, latest.ok_or(Error::NotFound)?)
    }

    /// Removes the versions of a deleted file for good. Returns `false` when the file exists.
    pub fn erase(&self, file: &VaultPath) -> Result<bool, Error> {
        let path = sync_path(file).ok_or(Error::NotFound)?;
        erase(&self.files, &path)
    }

    pub fn read(&self, file: &VaultPath, version: u64) -> Result<Vec<u8>, Error> {
        let path = sync_path(file).ok_or(Error::NotFound)?;
        let content = self.files.download(&path, Some(version))?;
        Ok(content.bytes)
    }
}
