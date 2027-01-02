use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    sync::Arc,
};

use notes_index::{IncomingError, IncomingLinks, Snapshot};
use vault::{Vault, VaultPath};

use crate::{ImportError, Names, Progress, Record};

/// A file that comes into the vault.
pub trait Incoming: Sync {
    /// The path in the folder for the import.
    fn path(&self) -> &VaultPath;

    /// What stays the same when the same file comes again.
    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(self.path().as_str())
    }
}

/// Where an import goes.
pub struct Target {
    pub vault: Vault,
    /// What the index knows of it, to keep links from leading to notes that were there before.
    pub index: Snapshot,
    pub folder: VaultPath,
    pub record: Record,
    pub progress: Arc<Progress>,
}

/// Which files come, and where each one goes.
pub struct Plan {
    pub links: IncomingLinks,
    /// Those that came before and are in the vault, which stay as they are.
    pub(crate) here: HashSet<VaultPath>,
    /// Those that came before and are not in the vault any more.
    pub(crate) gone: HashSet<VaultPath>,
}

impl Plan {
    /// Whether a file came before and is in the vault.
    pub fn is_here(&self, path: &VaultPath) -> bool {
        self.here.contains(path)
    }
}

impl Target {
    /// `files` are all that the other app has, each with a path of its own.
    pub fn plan<F: Incoming>(&self, files: &[F]) -> Result<Plan, ImportError> {
        let snapshot = self.vault.snapshot();
        let mut names = Names::default();
        for entry in snapshot.entries() {
            if entry.path().is_within(&self.folder) {
                names.keep(entry.path());
            }
        }
        let mut places = HashMap::new();
        let (mut here, mut gone) = (HashSet::new(), HashSet::new());
        for file in files {
            let path = file.path();
            match self.record.place(&file.key()) {
                Some(place) if snapshot.contains(place) => {
                    here.insert(path.clone());
                    places.insert(path, place.clone());
                    continue;
                }
                Some(_) => _ = gone.insert(path.clone()),
                None => {}
            }
            let wanted = self.folder.resolve(path.as_str());
            let wanted = wanted.map_err(IncomingError::from)?;
            places.insert(path, names.take_path(wanted));
        }
        let places = files.iter().map(|file| (file.path(), &places[file.path()]));
        let links = IncomingLinks::new(&self.index, places)?;
        Ok(Plan { links, here, gone })
    }
}
