use std::{
    cmp::Reverse,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{
    create_config_folder, lookup,
    path::VaultPath,
    staging::{Staging, rename_exclusive},
    state::config_folder,
};

pub(crate) struct Trash {
    folder: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TrashId(String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrashedItem {
    pub id: TrashId,
    pub path: VaultPath,
    pub deleted: SystemTime,
    /// How many files it holds. A file is one.
    pub files: usize,
}

impl TrashId {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// What is in the trash under one id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrashedContent {
    File(Vec<u8>),
    /// The files below the folder, as paths inside it.
    Folder(Vec<String>),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    path: VaultPath,
    deleted_at: u64,
}

impl Trash {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    pub fn put(&self, staging: &Staging, location: &Path, path: &VaultPath) -> io::Result<TrashId> {
        let deleted_at = milliseconds(SystemTime::now());
        let id = self.reserve(deleted_at)?;
        let record = serde_json::to_vec(&Record {
            path: path.clone(),
            deleted_at,
        })?;
        staging.new_file(&record)?.place(&self.record(&id))?;
        rename_exclusive(location, &self.item(&id, path))?;
        Ok(id)
    }

    fn reserve(&self, deleted_at: u64) -> io::Result<TrashId> {
        create_config_folder(&self.folder)?;
        let mut number = deleted_at;
        loop {
            let id = TrashId(number.to_string());
            match fs::create_dir(self.folder.join(&id.0)) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => number += 1,
                created => return created.map(|()| id),
            }
        }
    }

    fn record(&self, id: &TrashId) -> PathBuf {
        self.folder.join(format!("{}.json", id.0))
    }

    pub fn item(&self, id: &TrashId, path: &VaultPath) -> PathBuf {
        self.folder.join(&id.0).join(path.name())
    }

    pub fn get(&self, id: &TrashId) -> io::Result<TrashedItem> {
        let record: Record = serde_json::from_slice(&fs::read(self.record(id))?)?;
        let location = self.item(id, &record.path);
        let files = match fs::symlink_metadata(&location)?.is_dir() {
            true => files_in(&location)?.len(),
            false => 1,
        };
        Ok(TrashedItem {
            id: id.clone(),
            path: record.path,
            deleted: UNIX_EPOCH + Duration::from_millis(record.deleted_at),
            files,
        })
    }

    pub fn read(&self, id: &TrashId) -> io::Result<TrashedContent> {
        let item = self.get(id)?;
        let location = self.item(id, &item.path);
        if !fs::symlink_metadata(&location)?.is_dir() {
            return lookup::read(&location).map(TrashedContent::File);
        }
        self.read_folder(&item).map(TrashedContent::Folder)
    }

    /// The files in a deleted folder, as paths inside it. None when it is a file.
    pub fn read_folder(&self, item: &TrashedItem) -> io::Result<Vec<String>> {
        files_in(&self.item(&item.id, &item.path))
    }

    pub fn items(&self) -> io::Result<Vec<TrashedItem>> {
        let mut items = Vec::new();
        for id in self.ids()? {
            match self.get(&id) {
                Ok(item) => items.push(item),
                Err(error) => log::warn!("trash item {} is incomplete: {error}", id.0),
            }
        }
        items.sort_unstable_by_key(|item| Reverse(item.deleted));
        Ok(items)
    }

    fn ids(&self) -> io::Result<Vec<TrashId>> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut ids = Vec::new();
        for entry in entries {
            let entry = entry?;
            if entry.file_type()?.is_dir()
                && let Ok(name) = entry.file_name().into_string()
                && name.parse::<u64>().is_ok()
            {
                ids.push(TrashId(name));
            }
        }
        Ok(ids)
    }

    /// The folder with the comments of what is in the trash under `id`.
    pub fn comments(&self, id: &TrashId) -> VaultPath {
        let trash = config_folder().child("trash");
        trash.child(&format!("{}.comments", id.0))
    }

    pub fn remove_comments(&self, id: &TrashId) -> io::Result<()> {
        match fs::remove_dir_all(self.folder.join(self.comments(id).name())) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn remove(&self, id: &TrashId) -> io::Result<()> {
        fs::remove_dir_all(self.folder.join(&id.0))?;
        fs::remove_file(self.record(id))
    }
}

/// Every file in a folder, as paths inside it. None when it is a file.
pub(crate) fn files_in(folder: &Path) -> io::Result<Vec<String>> {
    let mut files = Vec::new();
    if fs::symlink_metadata(folder)?.is_dir() {
        list_files(folder, "", &mut files)?;
        files.sort_unstable();
    }
    Ok(files)
}

fn list_files(folder: &Path, prefix: &str, files: &mut Vec<String>) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type()?.is_dir() {
            list_files(&entry.path(), &format!("{path}/"), files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

fn milliseconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}
