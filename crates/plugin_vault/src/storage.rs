//! What plugins keep on this device: their `localStorage` and their databases. Each plugin has a
//! folder in `.pitaya/plugin-data`, which nothing syncs and which cannot be made again.

use std::{collections::BTreeMap, fs, io, path::PathBuf, sync::Arc, time::Duration};

use parking_lot::Mutex;
use plugin_host::{HostError, HostResult, PluginId};
use rustc_hash::FxHashMap;
use vault::{StatePath, Vault, VaultPath, create_config_folder};

type Values = BTreeMap<String, String>;

pub struct Storage {
    vault: Vault,
    plugins: Mutex<FxHashMap<PluginId, Arc<Stored>>>,
}

struct Stored {
    path: StatePath,
    content: Mutex<Content>,
    /// Held while the file is written or deleted.
    file: Mutex<()>,
}

struct Content {
    values: Values,
    is_saved: bool,
    /// Whether a save comes after the delay.
    is_due: bool,
}

impl Stored {
    fn save(&self, vault: &Vault) -> vault::Result<()> {
        let _file = self.file.lock();
        let values = {
            let mut content = self.content.lock();
            content.is_due = false;
            if content.is_saved {
                return Ok(());
            }
            content.is_saved = true;
            content.values.clone()
        };
        let saved = vault.update_state(&self.path, |saved: &mut Values| saved.clone_from(&values));
        if saved.is_err() {
            self.content.lock().is_saved = false;
        }
        saved
    }
}

/// A save that writes every value that came until then.
#[must_use = "the values only reach the disk when it is saved"]
pub struct DueSave {
    vault: Vault,
    plugin: PluginId,
    stored: Arc<Stored>,
}

impl DueSave {
    /// How long a value waits for others before all of them are written.
    pub const DELAY: Duration = Duration::from_millis(300);

    pub fn save(self) {
        if let Err(error) = self.stored.save(&self.vault) {
            log::error!("cannot save the values of plugin {}: {error}", self.plugin);
        }
    }
}

/// The folder of a plugin, from the folder of Pitaya.
fn folder(plugin: &PluginId) -> String {
    format!("plugin-data/{plugin}")
}

fn failed(error: impl ToString) -> HostError {
    HostError::Failed(error.to_string())
}

impl Storage {
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            plugins: Mutex::default(),
        }
    }

    /// Reads the values from the disk the first time.
    fn stored(&self, plugin: &PluginId) -> HostResult<Arc<Stored>> {
        let mut plugins = self.plugins.lock();
        if let Some(stored) = plugins.get(plugin) {
            return Ok(stored.clone());
        }
        let path = format!("{}/storage.json", folder(plugin));
        let path = StatePath::parse(&path).map_err(failed)?;
        let values: Option<Values> = self.vault.read_state(&path).map_err(failed)?;
        let stored = Arc::new(Stored {
            path,
            content: Mutex::new(Content {
                values: values.unwrap_or_default(),
                is_saved: true,
                is_due: false,
            }),
            file: Mutex::default(),
        });
        plugins.insert(plugin.clone(), stored.clone());
        Ok(stored)
    }

    pub fn value(&self, plugin: &PluginId, key: &str) -> HostResult<Option<String>> {
        Ok(self.stored(plugin)?.content.lock().values.get(key).cloned())
    }

    pub fn keys(&self, plugin: &PluginId) -> HostResult<Vec<String>> {
        let stored = self.stored(plugin)?;
        let content = stored.content.lock();
        Ok(content.values.keys().cloned().collect())
    }

    /// Keeps the value in memory. The first change since the last save answers with the next save.
    pub fn store(
        &self,
        plugin: &PluginId,
        key: &str,
        value: Option<String>,
    ) -> HostResult<Option<DueSave>> {
        let stored = self.stored(plugin)?;
        {
            let mut content = stored.content.lock();
            let before = match value.clone() {
                Some(value) => content.values.insert(key.to_owned(), value),
                None => content.values.remove(key),
            };
            if before == value {
                return Ok(None);
            }
            content.is_saved = false;
            if std::mem::replace(&mut content.is_due, true) {
                return Ok(None);
            }
        }
        Ok(Some(DueSave {
            vault: self.vault.clone(),
            plugin: plugin.clone(),
            stored,
        }))
    }

    /// Writes what is not on the disk yet.
    pub fn save_all(&self) {
        for (plugin, stored) in &*self.plugins.lock() {
            if let Err(error) = stored.save(&self.vault) {
                log::error!("cannot save the values of plugin {plugin}: {error}");
            }
        }
    }

    pub fn database(&self, plugin: &PluginId) -> HostResult<PathBuf> {
        create_config_folder(&self.locate(&folder(plugin))?).map_err(failed)?;
        self.locate(&format!("{}/database.redb", folder(plugin)))
    }

    fn locate(&self, path: &str) -> HostResult<PathBuf> {
        let path = VaultPath::parse(&format!(".pitaya/{path}")).map_err(failed)?;
        self.vault.locate(&path).map_err(failed)
    }

    /// Forgets everything that a plugin kept on this device. The plugin must not run.
    pub fn delete(&self, plugin: &PluginId) -> HostResult<()> {
        let stored = self.plugins.lock().remove(plugin);
        // A save that is still due must not bring the file back.
        let _file = stored.as_ref().map(|stored| {
            let file = stored.file.lock();
            stored.content.lock().is_saved = true;
            file
        });
        match fs::remove_dir_all(self.locate(&folder(plugin))?) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failed(error)),
            _ => Ok(()),
        }
    }
}

impl Drop for Storage {
    fn drop(&mut self) {
        self.save_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_does_not_bring_back_a_vault_that_was_moved() {
        let folder = tempfile::tempdir().unwrap();
        let (old, new) = (folder.path().join("Old"), folder.path().join("New"));
        fs::create_dir(&old).unwrap();
        let (vault, _events) = Vault::open_unwatched(&old).unwrap();
        let storage = Storage::new(vault);
        let id = PluginId::parse("counter").unwrap();
        let database = storage.database(&id).unwrap();
        assert!(database.parent().unwrap().is_dir());

        fs::rename(&old, new).unwrap();
        assert!(storage.database(&id).is_err());
        assert!(!old.exists());
    }
}
