//! What is downloaded so far. Each file is written whole or not at all, so what is there is complete.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

use jiff::Timestamp;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tempfile::NamedTempFile;

use crate::{Error, FileState, Id, Result, StoredFile};

const ABOUT: &str = "about.json";
const PEOPLE: &str = "people.json";
const PAGES: &str = "pages";
const DATABASES: &str = "databases";
const FILES: &str = "files";
/// All files of one import together.
const MOST_ROOM: u64 = 20 << 30;
/// Notion tells the time of a change without its seconds, so one right after the reading can have the
/// same time.
const BLUR_IN_SECONDS: i64 = 60;

/// A page as Notion sent it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageRecord {
    /// With its properties.
    pub page: Value,
    /// Absent for a page that is only known.
    pub content: Option<PageContent>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageContent {
    /// The change of the page that it belongs to, and when it was read.
    edited: String,
    read: Timestamp,
    /// Whether all of it came. What did not is asked for again when the import continues.
    is_whole: bool,
    pub blocks: Vec<Block>,
    pub files: Vec<StoredFile>,
}

/// A block as Notion sent it, with those inside of it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Block {
    pub block: Value,
    pub children: Vec<Block>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DatabaseRecord {
    pub database: Value,
    /// Empty for one that only shows the rows of others. Its views say of which.
    pub sources: Vec<SourceRecord>,
    /// With their filters, sorting and columns.
    pub views: Vec<Value>,
    pub files: Vec<StoredFile>,
}

/// A table of a database, which Notion calls a data source.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SourceRecord {
    pub source: Value,
    /// The pages of its rows, the oldest first.
    pub rows: Vec<Id>,
}

/// Something that did not come, by its id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub id: Id,
    pub reason: String,
}

impl PageRecord {
    /// Whether the content is that of the page as it is now.
    pub(crate) fn is_current(&self) -> bool {
        let edited = self.page["last_edited_time"].as_str().unwrap_or_default();
        let time: Option<Timestamp> = edited.parse().ok();
        self.content.as_ref().is_some_and(|content| {
            let is_later = |time: Timestamp| {
                content.read.as_second() >= time.as_second().saturating_add(BLUR_IN_SECONDS)
            };
            content.is_whole && content.edited == edited && time.is_some_and(is_later)
        })
    }
}

impl PageContent {
    /// `has_all_blocks` is false when Notion did not give what is inside of a block.
    pub(crate) fn new(
        page: &Value,
        blocks: Vec<Block>,
        has_all_blocks: bool,
        files: Vec<StoredFile>,
    ) -> Self {
        let edited = page["last_edited_time"].as_str().unwrap_or_default();
        let is_lost = |file: &StoredFile| matches!(file.state, FileState::Failed(_));
        Self {
            edited: edited.to_owned(),
            read: Timestamp::now(),
            is_whole: has_all_blocks && !files.iter().any(is_lost),
            blocks,
            files,
        }
    }
}

pub(crate) struct Folder {
    path: PathBuf,
    room: AtomicU64,
}

impl Folder {
    /// Only the person can look into it.
    pub(crate) fn create(path: &Path) -> Result<Self> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        for part in [PAGES, DATABASES, FILES] {
            let part = path.join(part);
            builder
                .create(&part)
                .map_err(|error| Error::disk(&part, error))?;
        }
        Self::open(path)
    }

    pub(crate) fn open(path: &Path) -> Result<Self> {
        let files = path.join(FILES);
        let size = || -> io::Result<u64> {
            let mut size = 0;
            for entry in fs::read_dir(&files)? {
                let entry = entry?;
                // What a download that was stopped did not finish.
                match entry.file_name().to_string_lossy().starts_with('.') {
                    true => fs::remove_file(entry.path())?,
                    false => size += entry.metadata()?.len(),
                }
            }
            Ok(size)
        };
        let size = size().map_err(|error| Error::disk(&files, error))?;
        Ok(Self {
            path: path.to_owned(),
            room: AtomicU64::new(MOST_ROOM.saturating_sub(size)),
        })
    }

    /// Takes `bytes` of the room that is left for files.
    pub(crate) fn has_room(&self, bytes: u64) -> bool {
        let take = |left: u64| left.checked_sub(bytes);
        self.room
            .try_update(Ordering::Relaxed, Ordering::Relaxed, take)
            .is_ok()
    }

    pub(crate) fn give_back(&self, bytes: u64) {
        self.room.fetch_add(bytes, Ordering::Relaxed);
    }

    pub(crate) fn new_file(&self) -> Result<(NamedTempFile, PathBuf)> {
        let files = self.path.join(FILES);
        let file = NamedTempFile::new_in(&files).map_err(|error| Error::disk(&files, error))?;
        let path = file.path().to_owned();
        Ok((file, path))
    }

    pub(crate) fn keep_file(&self, file: NamedTempFile, name: &str) -> Result<()> {
        let path = self.file(name);
        // One that is there from before makes room.
        let before = fs::metadata(&path).map_or(0, |before| before.len());
        let kept = file.persist(&path);
        kept.map_err(|error| Error::disk(&path, error.error))?;
        self.give_back(before);
        Ok(())
    }

    pub(crate) fn file(&self, name: &str) -> PathBuf {
        self.path.join(FILES).join(name)
    }

    pub(crate) fn page(&self, id: &Id) -> Result<Option<PageRecord>> {
        read(&self.place(PAGES, id))
    }

    pub(crate) fn keep_page(&self, id: &Id, record: &PageRecord) -> Result<()> {
        write(&self.place(PAGES, id), record)
    }

    pub(crate) fn database(&self, id: &Id) -> Result<Option<DatabaseRecord>> {
        read(&self.place(DATABASES, id))
    }

    pub(crate) fn keep_database(&self, id: &Id, record: &DatabaseRecord) -> Result<()> {
        write(&self.place(DATABASES, id), record)
    }

    pub(crate) fn people(&self) -> Result<Option<BTreeMap<Id, String>>> {
        read(&self.path.join(PEOPLE))
    }

    pub(crate) fn keep_people(&self, people: &BTreeMap<Id, String>) -> Result<()> {
        write(&self.path.join(PEOPLE), people)
    }

    fn place(&self, folder: &str, id: &Id) -> PathBuf {
        self.path.join(folder).join(format!("{id}.json"))
    }
}

pub(crate) fn read_about<T: DeserializeOwned>(folder: &Path) -> Result<Option<T>> {
    read(&folder.join(ABOUT))
}

pub(crate) fn write_about<T: Serialize>(folder: &Path, about: &T) -> Result<()> {
    write(&folder.join(ABOUT), about)
}

fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::disk(path, error)),
    };
    let value = serde_json::from_reader(BufReader::new(file));
    value.map(Some).map_err(|error| Error::disk(path, error))
}

fn write<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let write = || -> io::Result<()> {
        let folder = path.parent().unwrap_or(Path::new(""));
        let mut file = BufWriter::new(NamedTempFile::new_in(folder)?);
        serde_json::to_writer(&mut file, value)?;
        file.flush()?;
        let file = file.into_inner().map_err(|error| error.into_error())?;
        file.persist(path).map_err(|error| error.error)?;
        Ok(())
    };
    write().map_err(|error| Error::disk(path, error))
}
