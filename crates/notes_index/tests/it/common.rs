use std::fs;

use notes_index::{Index, Snapshot};
use tempfile::TempDir;
use vault::{Vault, VaultEvent, VaultPath};

pub struct Notes {
    pub folder: TempDir,
    pub vault: Vault,
    pub events: async_channel::Receiver<VaultEvent>,
    pub index: Index,
}

pub fn path(text: &str) -> VaultPath {
    VaultPath::parse(text).unwrap()
}

impl Notes {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in files {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self::open(folder)
    }

    pub fn open(folder: TempDir) -> Self {
        let (vault, events) = Vault::open(folder.path()).unwrap();
        let mut index = Index::open(vault.clone(), &vault.snapshot()).unwrap();
        while index.read_batch() {}
        Self {
            folder,
            vault,
            events,
            index,
        }
    }

    pub fn reopen(self) -> Self {
        let Self {
            folder,
            vault,
            events,
            index,
        } = self;
        drop((vault, events, index));
        Self::open(folder)
    }

    /// Applies what the vault reported and reads the changed notes.
    pub fn snapshot(&mut self) -> Snapshot {
        while let Ok(event) = self.events.try_recv() {
            self.index.apply(&event);
        }
        while self.index.read_batch() {}
        self.index.snapshot()
    }

    pub fn text(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join(path)).unwrap()
    }

    pub fn save(&self, note: &str, text: &str) {
        let path = path(note);
        let base = self.vault.read(&path).unwrap().revision;
        self.vault.edit(&path, base, text).unwrap();
    }
}
