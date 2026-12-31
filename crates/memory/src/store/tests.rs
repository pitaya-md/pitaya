mod crashes;
mod doubts;
mod processes;
mod random;
mod review;
mod suggestions;
mod switch;
mod writes;

use std::{
    collections::BTreeMap,
    fs,
    path::{MAIN_SEPARATOR, Path},
};

use tempfile::TempDir;

use super::*;
use crate::{AgentId, AgentName, Grant, Kind, MemoryNote, Mode, Reach};

struct Fixture {
    folder: TempDir,
    vault: Vault,
    store: Store,
    access: Access,
}

impl Fixture {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (vault, _events) = Vault::open(folder.path()).unwrap();
        turn_on(&vault).unwrap();
        let access = access_of(&vault, "claude-code");
        Self {
            folder,
            store: Store::new(vault.clone()),
            vault,
            access,
        }
    }

    fn create(&self, title: &str, text: &str) -> Written {
        self.create_with(title, text, &[])
    }

    fn create_with(&self, title: &str, text: &str, verdicts: &[Verdict]) -> Written {
        let memory = new_memory(title, text);
        self.store
            .create(&self.access, &memory, &[], verdicts)
            .unwrap()
    }

    fn update(&self, memory: MemoryId, old: &str, new: &str) -> Result<Written> {
        self.store.update(&self.access, memory, &[edit(old, new)])
    }

    fn text(&self, path: &VaultPath) -> String {
        fs::read_to_string(self.folder.path().join(path.as_str())).unwrap()
    }

    fn write(&self, raw: &str, text: &str) -> VaultPath {
        let location = self.folder.path().join(raw);
        fs::create_dir_all(location.parent().unwrap()).unwrap();
        fs::write(location, text).unwrap();
        path(raw)
    }

    fn memory(&self, path: &VaultPath) -> MemoryNote {
        MemoryNote::read(&self.text(path)).unwrap()
    }

    fn changes(&self) -> Vec<serde_json::Value> {
        records(self.folder.path(), "changes")
    }

    fn files(&self) -> BTreeMap<String, Option<Vec<u8>>> {
        files(self.folder.path())
    }
}

fn path(raw: &str) -> VaultPath {
    VaultPath::parse(raw).unwrap()
}

/// Connects the agent if it is not.
fn access_of(vault: &Vault, agent: &str) -> Access {
    let agent = AgentId::parse(agent).unwrap();
    let settings = Settings::read(vault.location()).unwrap();
    if !settings.agents().contains_key(&agent) {
        connect(vault, &agent, &work()).unwrap();
    }
    let settings = Settings::read(vault.location()).unwrap();
    settings.access(&agent).unwrap()
}

fn work() -> Grant {
    Grant::new(Mode::Suggest, Reach::These(vec![path("Work")]))
}

fn new_memory(title: &str, text: &str) -> NewMemory {
    NewMemory::new(Kind::Decision, title, text, Some("pitaya")).unwrap()
}

fn edit(old: &str, new: &str) -> TextEdit {
    TextEdit {
        old: old.to_owned(),
        new: new.to_owned(),
    }
}

fn records(root: &Path, kind: &str) -> Vec<serde_json::Value> {
    let folder = root.join(".pitaya/memory").join(kind);
    if !folder.exists() {
        return Vec::new();
    }
    files(&folder)
        .into_values()
        .map(|bytes| serde_json::from_slice(&bytes.unwrap()).unwrap())
        .collect()
}

fn files(root: &Path) -> BTreeMap<String, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let location = entry.unwrap().path();
            let name = location.strip_prefix(root).unwrap().display().to_string();
            let name = name.replace(MAIN_SEPARATOR, "/");
            if location.is_dir() {
                found.insert(name, None);
                folders.push(location);
            } else {
                found.insert(name, Some(fs::read(location).unwrap()));
            }
        }
    }
    found
}
