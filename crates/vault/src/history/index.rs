//! Which folder of the history belongs to which note.

use std::{
    collections::{BTreeMap, hash_map::Entry},
    fs, io,
};

use rustc_hash::{FxHashMap, FxHashSet};
use serde::{Deserialize, Deserializer, Serialize};

use crate::{
    Error, Result, Vault, create_config_folder, lookup, note::Revision, path::VaultPath,
    state::config_folder,
};

/// Says which note a folder belongs to, when that is not the one whose path gave the folder its id.
pub(super) const NOTE_FILE: &str = "note.json";
const INDEX_FILE: &str = "index.json";
const BROKEN_INDEX_FILE: &str = "index.broken.json";
const ID_DIGITS: usize = 24;

/// The name of a folder of the history. The index is a file that anyone can change and the folder
/// can be deleted, so an id never holds anything that leads to another place.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub(super) struct HistoryId(String);

impl HistoryId {
    pub(super) fn parse(id: &str) -> Option<Self> {
        let is_name = !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
        is_name.then(|| Self(id.to_owned()))
    }

    /// The id of the first folder of the note at `path`.
    pub(super) fn first(path: &str) -> Self {
        let hash = Revision::of(path.as_bytes()).to_string();
        Self(hash.chars().take(ID_DIGITS).collect())
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Folders by the path of their note.
pub(super) type Notes = BTreeMap<String, HistoryId>;

#[derive(Serialize, Deserialize)]
struct IndexFile {
    version: u32,
    #[serde(deserialize_with = "usable")]
    notes: Notes,
}

#[derive(Serialize, Deserialize)]
struct NoteFile {
    path: String,
}

fn new_index() -> IndexFile {
    IndexFile {
        version: 1,
        notes: Notes::new(),
    }
}

pub(super) fn history_path() -> VaultPath {
    config_folder().child("history")
}

/// Leaves out the entries whose id is not one.
fn usable<'de, D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Notes, D::Error> {
    let notes = BTreeMap::<String, String>::deserialize(deserializer)?;
    let ids = notes
        .into_iter()
        .filter_map(|(path, id)| Some((path, HistoryId::parse(&id)?)));
    Ok(ids.collect())
}

impl Vault {
    /// Reads the index. One that is damaged or missing is made again from the folders.
    pub(super) fn history_index(&self) -> Result<Notes> {
        let path = history_path().child(INDEX_FILE);
        match self.read_json::<IndexFile>(&path) {
            Ok(Some(index)) => Ok(index.notes),
            Ok(None) => self.repair_history_index(),
            Err(Error::InvalidState { source, .. }) => {
                log::warn!("the index of the history is damaged and made again: {source}");
                let root = self.history_root()?;
                fs::rename(root.join(INDEX_FILE), root.join(BROKEN_INDEX_FILE))
                    .map_err(|error| Error::io(&root, error))?;
                self.repair_history_index()
            }
            Err(error) => Err(error),
        }
    }

    /// Changes the entries that `update` changes, and no others. Another app may have added some.
    pub(super) fn update_history_index<R>(
        &self,
        mut update: impl FnMut(&mut Notes) -> R,
    ) -> Result<R> {
        let path = history_path().child(INDEX_FILE);
        self.update_json(&path, Some(new_index), |index: &mut IndexFile| {
            update(&mut index.notes)
        })
    }

    pub(super) fn history_folders(&self) -> Result<Vec<HistoryId>> {
        let root = self.history_root()?;
        let failed = |error| Error::io(&root, error);
        let entries = match fs::read_dir(&root) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries.map_err(failed)?,
        };
        let mut folders = Vec::new();
        for entry in entries {
            let entry = entry.map_err(failed)?;
            if entry.file_type().map_err(failed)?.is_dir()
                && let Ok(name) = entry.file_name().into_string()
                && let Some(id) = HistoryId::parse(&name)
            {
                folders.push(id);
            }
        }
        Ok(folders)
    }

    /// The folder of a note that has versions.
    pub(super) fn history_of(&self, note: &VaultPath, index: &Notes) -> Result<Option<HistoryId>> {
        if let Some(id) = index.get(note.as_str()) {
            return Ok(Some(id.clone()));
        }
        let key = self.inner.key(note);
        let mut listed = index.iter();
        let same = listed.find(|(path, _)| {
            VaultPath::parse(path).is_ok_and(|path| self.inner.key(&path) == key)
        });
        if let Some((_, id)) = same {
            return Ok(Some(id.clone()));
        }
        let id = HistoryId::first(note.as_str());
        let is_own = !index.values().any(|taken| *taken == id)
            && self.history_folder(&id)?.is_dir()
            && self.is_noted(&id, note)?;
        Ok(is_own.then_some(id))
    }

    /// The folders of all notes at or below `path`. `notes` are the ones that are there, because a
    /// note that never moved may be in no index.
    pub(super) fn histories_within(
        &self,
        path: &VaultPath,
        notes: &[VaultPath],
        index: &Notes,
    ) -> Result<Vec<(VaultPath, HistoryId)>> {
        let within = self.inner.key(path);
        let mut found = Vec::new();
        let mut listed = FxHashSet::default();
        for (note, id) in index {
            if let Ok(note) = VaultPath::parse(note) {
                let key = self.inner.key(&note);
                if key.is_within(&within) {
                    found.push((note, id.clone()));
                    listed.insert(key);
                }
            }
        }
        let folders: FxHashSet<_> = self.history_folders()?.into_iter().collect();
        let taken: FxHashSet<&HistoryId> = index.values().collect();
        for note in notes.iter().filter(|note| note.is_markdown()) {
            let id = HistoryId::first(note.as_str());
            if !listed.contains(&self.inner.key(note))
                && folders.contains(&id)
                && !taken.contains(&id)
                && self.is_noted(&id, note)?
            {
                found.push((note.clone(), id));
            }
        }
        Ok(found)
    }

    /// Whether a folder with the id of `note` does not say that it belongs to another one.
    fn is_noted(&self, id: &HistoryId, note: &VaultPath) -> Result<bool> {
        let noted = self.noted_path(id)?;
        Ok(noted.is_none_or(|path| path == note.as_str()))
    }

    fn noted_path(&self, id: &HistoryId) -> Result<Option<String>> {
        let location = self.history_folder(id)?.join(NOTE_FILE);
        match lookup::read(&location) {
            Ok(bytes) => {
                let file = serde_json::from_slice::<NoteFile>(&bytes);
                Ok(file.ok().map(|file| file.path))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::io(&location, error)),
        }
    }

    /// Does not wait for the disk, because [`Vault::tidy_history`] writes a lost file again.
    pub(super) fn write_note_file(&self, id: &HistoryId, note: &VaultPath) -> Result<()> {
        let folder = self.history_folder(id)?;
        let file = NoteFile {
            path: note.as_str().to_owned(),
        };
        let write = || {
            create_config_folder(&folder)?;
            let unfinished = folder.join("note.tmp");
            fs::write(&unfinished, serde_json::to_vec(&file)?)?;
            fs::rename(&unfinished, folder.join(NOTE_FILE))
        };
        write().map_err(|error| Error::io(&folder, error))
    }

    fn is_there(&self, path: &str) -> bool {
        VaultPath::parse(path).is_ok_and(|path| {
            let location = self.inner.root.join(path.as_str());
            fs::symlink_metadata(location).is_ok()
        })
    }

    /// Brings the index and what the folders say about themselves in line. When they disagree, the
    /// note that is in the vault is right: the other one is what an app wrote that did not know of
    /// the move.
    pub(super) fn repair_history_index(&self) -> Result<Notes> {
        let folders = self.history_folders()?;
        if folders.is_empty() {
            return Ok(Notes::new());
        }
        let path = history_path().child(INDEX_FILE);
        let stored = self.read_json::<IndexFile>(&path)?;
        let index = stored.map(|index| index.notes).unwrap_or_default();
        let listed: FxHashMap<&HistoryId, &str> =
            index.iter().map(|(path, id)| (id, path.as_str())).collect();
        let snapshot = self.snapshot();
        let first_ids: FxHashMap<HistoryId, &str> = snapshot
            .entries()
            .filter(|entry| !entry.is_folder() && entry.path().is_markdown())
            .map(|entry| {
                (
                    HistoryId::first(entry.path().as_str()),
                    entry.path().as_str(),
                )
            })
            .collect();

        let mut owners: FxHashMap<String, HistoryId> = FxHashMap::default();
        let mut merged = Vec::new();
        let mut stale = Vec::new();
        for id in folders {
            let noted = self.noted_path(&id)?;
            let by_index = listed.get(&id).copied();
            let owner = match (by_index, noted.as_deref()) {
                (Some(by_index), Some(noted))
                    if by_index != noted && !self.is_there(by_index) && self.is_there(noted) =>
                {
                    stale.push(by_index.to_owned());
                    noted
                }
                (Some(owner), _) | (None, Some(owner)) => owner,
                (None, None) => match first_ids.get(&id) {
                    Some(owner) => owner,
                    None => continue,
                },
            };
            let is_plain = noted.is_none() && id == HistoryId::first(owner);
            if !is_plain
                && noted.as_deref() != Some(owner)
                && let Ok(owner) = VaultPath::parse(owner)
            {
                self.write_note_file(&id, &owner)?;
            }
            match owners.entry(owner.to_owned()) {
                Entry::Occupied(first) => merged.push((id, first.get().clone())),
                Entry::Vacant(first) => {
                    first.insert(id);
                }
            }
        }
        for (from, into) in &merged {
            self.merge_histories(from, into)?;
        }
        self.update_history_index(|notes| {
            for path in &stale {
                notes.remove(path);
            }
            for (path, id) in &owners {
                notes.insert(path.clone(), id.clone());
            }
            notes.clone()
        })
    }
}
