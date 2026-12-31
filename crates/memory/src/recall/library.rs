use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::SystemTime,
};

use jiff::Timestamp;
use markdown::{Document, Frontmatter};
use search::{Index, LoadError, SaveError};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use vault::{Entry, FileStamp, Vault, VaultPath};

use super::words::terms;
use crate::{Access, AgentName, Kind, MemoryId, MemoryNote, Status, link::doubts};

const FOLDER: &str = ".pitaya/cache/memory";
/// Raise this when the words, the catalog or the indexed fields change.
const VERSION: u32 = 2;
/// Fewer changed notes than this are read again after a restart, which takes less time than
/// writing the index of a large vault after every edit.
const UNSAVED_NOTES: usize = 100;
const MAX_READERS: usize = 4;
const QUEUED_NOTES: usize = 64;

/// What recall keeps on disk: a catalog of the memories, an index of their words, and another
/// index for the notes in the folders that the person added.
///
/// The parts are written one after another, by any number of processes. That is safe because each
/// one is replaced in one step and compared with the notes on its own.
pub(super) struct Library {
    folder: PathBuf,
    access: Access,
    version: u64,
    pub catalog: BTreeMap<VaultPath, CatalogEntry>,
    pub memories: Index,
    pub notes: Index,
    /// The memories that disagree with each one, while the person has not decided.
    pub disputed: BTreeMap<VaultPath, Vec<VaultPath>>,
    unsaved_notes: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct CatalogEntry {
    modified: SystemTime,
    size: u64,
    /// Absent for a note in the memory folder that is not a memory.
    pub memory: Option<Arc<MemoryNote>>,
}

impl CatalogEntry {
    /// When the memory was made, as far as anyone knows.
    pub fn time(&self) -> Timestamp {
        let created = self.memory.as_ref().and_then(|memory| memory.created);
        created.unwrap_or_else(|| self.changed())
    }

    pub fn changed(&self) -> Timestamp {
        Timestamp::try_from(self.modified).unwrap_or(Timestamp::MIN)
    }

    fn is_current(&self, stamp: &FileStamp) -> bool {
        self.modified == stamp.modified && self.size == stamp.size
    }
}

impl Library {
    /// Reads what an earlier session left. The indexes are not in line with the vault yet.
    pub fn load(vault: &Vault, access: &Access) -> Self {
        let folder = vault.location().join(FOLDER);
        Self {
            catalog: load_catalog(&folder.join(catalog_name())),
            memories: load_index(&folder.join(index_name("memories"))),
            notes: load_index(&folder.join(index_name("notes"))),
            folder,
            access: access.clone(),
            version: u64::MAX,
            disputed: BTreeMap::new(),
            unsaved_notes: 0,
        }
    }

    pub fn delete(vault: &Vault) -> io::Result<()> {
        match fs::remove_dir_all(vault.location().join(FOLDER)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    pub fn memory(&self, path: &str) -> Option<&Arc<MemoryNote>> {
        self.catalog.get(path)?.memory.as_ref()
    }

    pub fn all_memories(
        &self,
    ) -> impl Iterator<Item = (&VaultPath, &CatalogEntry, &Arc<MemoryNote>)> {
        let entries = self.catalog.iter();
        entries.filter_map(|(path, entry)| Some((path, entry, entry.memory.as_ref()?)))
    }

    /// Fails only when the index cannot be stored. The library is up to date even then.
    pub fn refresh(&mut self, vault: &Vault, access: &Access) -> Result<(), SaveError> {
        let snapshot = vault.snapshot();
        if self.version == snapshot.version() && self.access == *access {
            return Ok(());
        }
        let readable: Vec<(&VaultPath, &FileStamp)> = snapshot
            .entries()
            .filter(|entry| entry.path().is_markdown() && access.can_read(entry.path()))
            .filter_map(|entry: &Entry| Some((entry.path(), entry.stamp()?)))
            .collect();
        let (memories, notes): (Vec<_>, Vec<_>) = readable
            .into_iter()
            .partition(|(path, _)| access.can_write(path));
        self.version = snapshot.version();
        self.access = access.clone();
        let memories = self.refresh_memories(vault, &memories);
        self.disputed = self.doubts();
        let notes = self.refresh_notes(vault, &notes);
        memories.and(notes)
    }

    fn doubts(&self) -> BTreeMap<VaultPath, Vec<VaultPath>> {
        let memories: Vec<(&VaultPath, &MemoryNote)> = self
            .all_memories()
            .map(|(path, _, memory)| (path, &**memory))
            .collect();
        let mut disputed: BTreeMap<_, Vec<_>> = BTreeMap::new();
        for (new, old) in doubts(&memories) {
            for (one, other) in [(new, old), (old, new)] {
                let others = disputed.entry(memories[one].0.clone()).or_default();
                others.push(memories[other].0.clone());
            }
        }
        disputed
    }

    /// Each path once, with the memories that disagree with it right after it.
    pub fn beside_doubts(&self, paths: impl IntoIterator<Item = VaultPath>) -> Vec<VaultPath> {
        let mut known = BTreeSet::new();
        let mut together = Vec::new();
        for path in paths {
            let others = self.disputed.get(&path).into_iter().flatten().cloned();
            let others: Vec<_> = others.collect();
            let fresh = std::iter::once(path).chain(others);
            together.extend(fresh.filter(|path| known.insert(path.clone())));
        }
        together
    }

    fn refresh_memories(
        &mut self,
        vault: &Vault,
        on_disk: &[(&VaultPath, &FileStamp)],
    ) -> Result<(), SaveError> {
        let before = (self.catalog.len(), self.memories.len());
        let present: BTreeMap<&VaultPath, &FileStamp> = on_disk.iter().copied().collect();
        self.catalog.retain(|path, entry| {
            present
                .get(path)
                .is_some_and(|stamp| entry.is_current(stamp))
        });
        let known = on_disk.iter().filter(|(path, _)| {
            let entry = self.catalog.get(*path);
            entry.is_none_or(|entry| entry.memory.is_some())
        });
        let mut stale = self
            .memories
            .reconcile(known.map(|(path, stamp)| (path.as_str(), stamp.modified)));
        if self.memories.len() < before.1 {
            self.memories.purge();
        }
        stale.extend(
            on_disk
                .iter()
                .filter(|(path, _)| !self.catalog.contains_key(*path))
                .map(|(path, _)| path.as_str()),
        );
        stale.sort_unstable();
        stale.dedup();
        let paths: Vec<&VaultPath> = on_disk
            .iter()
            .map(|(path, _)| *path)
            .filter(|path| stale.binary_search(&path.as_str()).is_ok())
            .collect();
        let mut documents = Vec::new();
        read_all(
            vault,
            &paths,
            |read| {
                let memory = MemoryNote::read(&read.text).ok().map(Arc::new);
                (memory, read)
            },
            |(memory, read)| {
                if memory.is_some() {
                    documents.push(document(&read));
                } else {
                    self.memories.remove(read.path.as_str());
                }
                self.catalog.insert(
                    read.path.clone(),
                    CatalogEntry {
                        modified: read.stamp.modified,
                        size: read.stamp.size,
                        memory,
                    },
                );
            },
        );
        self.memories.insert(documents);
        if !stale.is_empty() || before != (self.catalog.len(), self.memories.len()) {
            self.save_index("memories", &self.memories)?;
            self.save_catalog()?;
        }
        Ok(())
    }

    fn refresh_notes(
        &mut self,
        vault: &Vault,
        on_disk: &[(&VaultPath, &FileStamp)],
    ) -> Result<(), SaveError> {
        let before = self.notes.len();
        let stale = self.notes.reconcile(
            on_disk
                .iter()
                .map(|(path, stamp)| (path.as_str(), stamp.modified)),
        );
        let has_removed = self.notes.len() < before;
        if has_removed {
            self.notes.purge();
        }
        self.unsaved_notes += stale.len();
        let mut stale = stale;
        stale.sort_unstable();
        let paths: Vec<&VaultPath> = on_disk
            .iter()
            .map(|(path, _)| *path)
            .filter(|path| stale.binary_search(&path.as_str()).is_ok())
            .collect();
        let (documents, received) = mpsc::sync_channel(QUEUED_NOTES);
        thread::scope(|scope| {
            scope.spawn(|| {
                let documents = documents;
                read_all(
                    vault,
                    &paths,
                    |read| document(&read),
                    |document| {
                        if documents.send(document).is_err() {
                            log::error!("the memory index stopped while it was built");
                        }
                    },
                );
            });
            self.notes.insert(received);
        });
        if has_removed || self.unsaved_notes >= UNSAVED_NOTES {
            self.save_index("notes", &self.notes)?;
            self.unsaved_notes = 0;
        }
        Ok(())
    }

    fn save_index(&self, name: &str, index: &Index) -> Result<(), SaveError> {
        vault::create_config_folder(&self.folder)?;
        let path = self.folder.join(index_name(name));
        index.snapshot().save(&path)
    }

    fn save_catalog(&self) -> Result<(), SaveError> {
        let stored: Vec<StoredEntry> = self.catalog.iter().map(StoredEntry::from).collect();
        vault::create_config_folder(&self.folder)?;
        let mut file = NamedTempFile::new_in(&self.folder)?;
        file.write_all(&serde_json::to_vec(&stored).map_err(io::Error::from)?)?;
        file.persist(self.folder.join(catalog_name()))
            .map_err(|error| error.error)?;
        Ok(())
    }
}

fn index_name(name: &str) -> String {
    format!("{name}-{VERSION}.index")
}

fn catalog_name() -> String {
    format!("catalog-{VERSION}.json")
}

/// A missing or damaged index is built again, so it is never an error.
fn load_index(path: &Path) -> Index {
    Index::load(path).unwrap_or_else(|error| {
        if !matches!(&error, LoadError::Io(error) if error.kind() == io::ErrorKind::NotFound) {
            log::warn!("{}: {error}", path.display());
        }
        Index::new()
    })
}

fn load_catalog(path: &Path) -> BTreeMap<VaultPath, CatalogEntry> {
    let read = || -> io::Result<Vec<StoredEntry>> { Ok(serde_json::from_slice(&fs::read(path)?)?) };
    match read() {
        Ok(entries) => entries.into_iter().filter_map(StoredEntry::parse).collect(),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::warn!("{}: {error}", path.display());
            }
            BTreeMap::new()
        }
    }
}

/// Reads and prepares notes on a few threads. Notes that vanished or are no text are left out.
fn read_all<T: Send>(
    vault: &Vault,
    paths: &[&VaultPath],
    prepare: impl Fn(vault::Note) -> T + Sync,
    mut accept: impl FnMut(T),
) {
    if paths.is_empty() {
        return;
    }
    let readers = thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MAX_READERS);
    let share = paths.len().div_ceil(readers);
    let (sender, received) = mpsc::sync_channel(QUEUED_NOTES);
    thread::scope(|scope| {
        for paths in paths.chunks(share) {
            let sender = sender.clone();
            let prepare = &prepare;
            scope.spawn(move || {
                for path in paths {
                    match vault.read(path) {
                        Ok(note) => {
                            if sender.send(prepare(note)).is_err() {
                                return;
                            }
                        }
                        Err(error) => log::warn!("recall leaves out a note: {error}"),
                    }
                }
            });
        }
        drop(sender);
        received.into_iter().for_each(&mut accept);
    });
}

/// The words of a note. Its links take the place of tags, so that the notes that link to a memory
/// can be found.
fn document(note: &vault::Note) -> search::Document {
    let body = &note.text[body_start(&note.text)..];
    let (headings, links) = match Document::parse(body) {
        Ok(document) => {
            let headings = document.headings();
            let headings: Vec<String> = headings
                .flat_map(|heading| terms(&body[heading.resolve(heading.text)]))
                .collect();
            let links: BTreeSet<String> = document
                .links()
                .map(|link| body[link.resolve(link.target)].to_owned())
                .collect();
            (headings.join(" "), links.into_iter().collect())
        }
        Err(_) => Default::default(),
    };
    search::Document {
        id: note.path.as_str().to_owned(),
        title: terms(note.path.split_extension().0).join(" "),
        path: note.path.as_str().to_owned(),
        body: terms(body).join(" "),
        tags: links,
        properties: vec![("aliases".to_owned(), headings)],
        modified: note.stamp.modified,
    }
}

pub(super) fn body_start(text: &str) -> usize {
    Frontmatter::read(text).map_or(0, |frontmatter| frontmatter.range().end)
}

#[derive(Serialize, Deserialize)]
struct StoredEntry {
    path: VaultPath,
    modified: SystemTime,
    size: u64,
    memory: Option<StoredMemory>,
}

#[derive(Serialize, Deserialize)]
struct StoredMemory {
    id: String,
    kind: String,
    status: String,
    title: Option<String>,
    project: Option<String>,
    agent: Option<String>,
    created: Option<String>,
    is_reviewed: bool,
    supersedes: Vec<String>,
    disagrees_with: Vec<String>,
}

impl From<(&VaultPath, &CatalogEntry)> for StoredEntry {
    fn from((path, entry): (&VaultPath, &CatalogEntry)) -> Self {
        let memory = entry.memory.as_ref().map(|memory| StoredMemory {
            id: memory.id.to_string(),
            kind: memory.kind.as_str().to_owned(),
            status: memory.status.as_str().to_owned(),
            title: memory.title.clone(),
            project: memory.project.clone(),
            agent: memory.agent.as_ref().map(|agent| agent.as_str().to_owned()),
            created: memory.created.map(|created| created.to_string()),
            is_reviewed: memory.is_reviewed,
            supersedes: memory.supersedes.clone(),
            disagrees_with: memory.disagrees_with.clone(),
        });
        Self {
            path: path.clone(),
            modified: entry.modified,
            size: entry.size,
            memory,
        }
    }
}

impl StoredEntry {
    /// Nothing for an entry that this version cannot read, whose note is then read again.
    fn parse(self) -> Option<(VaultPath, CatalogEntry)> {
        let memory = match self.memory {
            Some(stored) => Some(Arc::new(stored.parse()?)),
            None => None,
        };
        let entry = CatalogEntry {
            modified: self.modified,
            size: self.size,
            memory,
        };
        Some((self.path, entry))
    }
}

impl StoredMemory {
    fn parse(self) -> Option<MemoryNote> {
        Some(MemoryNote {
            id: MemoryId::parse(&self.id)?,
            kind: Kind::parse(&self.kind)?,
            status: Status::parse(&self.status)?,
            title: self.title,
            project: self.project,
            agent: self.agent.and_then(|agent| AgentName::parse(&agent).ok()),
            created: self.created.and_then(|created| created.parse().ok()),
            is_reviewed: self.is_reviewed,
            supersedes: self.supersedes,
            disagrees_with: self.disagrees_with,
        })
    }
}
