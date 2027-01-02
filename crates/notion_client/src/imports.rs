//! The one import that can be on its way, and its key. The key is in the keychain only while the
//! folder is there: it comes after the folder, and goes before it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, TryLockError},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use jiff::{SignedDuration, Timestamp};
use secrets::{Secret, SecretStore};
use serde::{Deserialize, Serialize};

use crate::{
    Account, Client, DatabaseRecord, Error, Id, PageRecord, Progress, Result, StoredFile, Summary,
    crawl::Crawl,
    files::FileState,
    folder::{Folder, read_about, write_about},
};

/// Names what the keychain keeps. Another name would leave a key behind.
const KEY: &str = "notion";
const FOLDER: &str = "notion";
const LOCK: &str = "notion.lock";
const LONGEST_REST: SignedDuration = SignedDuration::from_hours(7 * 24);

/// What to bring.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// Everything inside of them comes too.
    pub roots: Vec<Root>,
    /// Pages and data sources that stay out, wherever they are.
    pub excluded: BTreeSet<Id>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    Page(Id),
    /// The `database` of an [`ItemKind::Database`](crate::ItemKind::Database).
    Database(Id),
}

/// An import that stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub began: Timestamp,
    /// The name of the workspace.
    pub workspace: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct About {
    account: Account,
    choice: Choice,
    began: Timestamp,
    used: Timestamp,
}

/// Where imports from Notion wait until they are done.
pub struct Imports {
    /// For the folder and its lock, among the data of the app.
    parent: PathBuf,
    secrets: Arc<dyn SecretStore>,
}

/// Holds the import, so that no other window or program uses it at the same time.
struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        if let Err(error) = file_lock::unlock(&self.0) {
            log::warn!("an import from Notion stays locked until the app closes: {error}");
        }
    }
}

impl Imports {
    pub fn new(parent: PathBuf, secrets: Arc<dyn SecretStore>) -> Self {
        Self { parent, secrets }
    }

    fn folder(&self) -> PathBuf {
        self.parent.join(FOLDER)
    }

    fn lock(&self) -> Result<Lock> {
        let path = self.parent.join(LOCK);
        let open = || {
            fs::create_dir_all(&self.parent)?;
            File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(&path)
        };
        let file = open().map_err(|error| Error::disk(&path, error))?;
        match file_lock::try_lock(&file) {
            Ok(()) => Ok(Lock(file)),
            Err(TryLockError::WouldBlock) => Err(Error::InUse),
            Err(TryLockError::Error(error)) => Err(Error::disk(&path, error)),
        }
    }

    pub fn unfinished(&self) -> Result<Option<Unfinished>> {
        let about: Option<About> = read_about(&self.folder())?;
        Ok(about.map(|about| Unfinished {
            began: about.began,
            workspace: about.account.name,
        }))
    }

    /// The key of the import that is not finished, unless the person had it forgotten.
    pub fn key(&self) -> Result<Option<Secret>> {
        let key = self.secrets.get(KEY)?;
        let key = key.and_then(|key| String::from_utf8(key.to_vec()).ok());
        Ok(key.map(Secret::new))
    }

    /// The import can go on, but asks for the key again.
    pub fn forget_key(&self) -> Result<()> {
        Ok(self.secrets.delete(KEY)?)
    }

    /// Starts a new import, when there is none that is not finished.
    pub fn begin(&self, client: &Client, choice: Choice, progress: &Progress) -> Result<Download> {
        let lock = self.lock()?;
        let path = self.folder();
        if read_about::<About>(&path)?.is_some() {
            return Err(Error::Unfinished);
        }
        let account = client.account(progress)?;
        self.remove()?;
        let folder = Folder::create(&path)?;
        let now = Timestamp::now();
        let about = About {
            account,
            choice,
            began: now,
            used: now,
        };
        write_about(&path, &about)?;
        Ok(self.download(client, lock, folder, about.choice))
    }

    /// Goes on with the import that is not finished. The key has to be one of the same connection.
    pub fn resume(&self, client: &Client, progress: &Progress) -> Result<Download> {
        let lock = self.lock()?;
        let path = self.folder();
        let about: Option<About> = read_about(&path)?;
        let mut about = about.ok_or(Error::NothingToContinue)?;
        if !client.account(progress)?.is_same(&about.account) {
            return Err(Error::OtherAccount);
        }
        about.used = Timestamp::now();
        write_about(&path, &about)?;
        let folder = Folder::open(&path)?;
        Ok(self.download(client, lock, folder, about.choice))
    }

    fn download(&self, client: &Client, lock: Lock, folder: Folder, choice: Choice) -> Download {
        let key = client.key().expose().as_bytes();
        let is_key_kept = match self.secrets.set(KEY, key) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("the key for Notion is only in memory: {error}");
                false
            }
        };
        Download {
            folder,
            choice,
            is_key_kept,
            _lock: lock,
        }
    }

    /// Forgets the import and its key, when it is done or nobody wants it.
    pub fn discard(&self) -> Result<()> {
        let _lock = self.lock()?;
        self.remove()
    }

    /// Discards an import that nobody went on with for a week, or that has no beginning. For when the
    /// app starts: without such an import it does not touch the keychain.
    pub fn clean_up(&self, now: Timestamp) -> Result<()> {
        if !is_there(&self.folder())? {
            return Ok(());
        }
        let _lock = match self.lock() {
            Err(Error::InUse) => return Ok(()),
            lock => lock?,
        };
        let about: Option<About> = match read_about(&self.folder()) {
            Ok(about) => about,
            Err(error) => {
                log::warn!("an import from Notion cannot be read: {error}");
                None
            }
        };
        let is_recent = |about: About| now.duration_since(about.used).abs() <= LONGEST_REST;
        match about.is_some_and(is_recent) {
            true => Ok(()),
            false => self.remove(),
        }
    }

    fn remove(&self) -> Result<()> {
        let folder = self.folder();
        if !is_there(&folder)? {
            return Ok(());
        }
        self.secrets.delete(KEY)?;
        fs::remove_dir_all(&folder).map_err(|error| Error::disk(&folder, error))
    }
}

fn is_there(folder: &Path) -> Result<bool> {
    folder
        .try_exists()
        .map_err(|error: io::Error| Error::disk(folder, error))
}

/// An import on its way. Dropping it keeps what is there.
pub struct Download {
    folder: Folder,
    choice: Choice,
    /// Whether the key is in the keychain, so that the import can go on after the app closes without
    /// asking for it.
    pub is_key_kept: bool,
    _lock: Lock,
}

impl Download {
    /// Brings everything that is not here yet or changed in Notion. This takes long: it is not for the
    /// thread of a window.
    ///
    /// Answers what is here, and why it stopped before the end.
    pub fn run(&self, client: &Client, progress: &Progress) -> (Summary, Option<Error>) {
        let crawl = Crawl::new(client, &self.folder, &self.choice.excluded, progress);
        crawl.run(&self.choice.roots)
    }

    pub fn page(&self, id: &Id) -> Result<Option<PageRecord>> {
        self.folder.page(id)
    }

    pub fn database(&self, id: &Id) -> Result<Option<DatabaseRecord>> {
        self.folder.database(id)
    }

    /// The names of the people in the workspace, as far as the key may know them.
    pub fn people(&self) -> Result<BTreeMap<Id, String>> {
        Ok(self.folder.people()?.unwrap_or_default())
    }

    /// Where a file is on this computer.
    pub fn file(&self, file: &StoredFile) -> Option<PathBuf> {
        match &file.state {
            FileState::Here(name) => Some(self.folder.file(name)),
            _ => None,
        }
    }
}
