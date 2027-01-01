//! The keys and passwords that plugins ask to keep. They are in the keychain of the system, and all
//! plugins of a vault with the permission for it share them, as in Obsidian.

use std::sync::Arc;

use parking_lot::Mutex;
use plugin_host::{HostError, HostResult};
use secrets::{SecretError, SecretStore};
use vault::Vault;

pub struct Secrets {
    vault: Vault,
    store: Arc<dyn SecretStore>,
    /// Held while the list of names changes, which is an entry of its own.
    names: Mutex<()>,
}

fn failed(error: SecretError) -> HostError {
    HostError::Failed(error.to_string())
}

impl Secrets {
    pub fn new(vault: Vault, store: Arc<dyn SecretStore>) -> Self {
        Self {
            vault,
            store,
            names: Mutex::default(),
        }
    }

    fn entry(&self, name: &str) -> HostResult<String> {
        let info = self.vault.info();
        let info = info.map_err(|error| HostError::Failed(error.to_string()))?;
        Ok(format!("{}/{name}", info.id))
    }

    pub fn get(&self, id: &str) -> HostResult<Option<String>> {
        let entry = self.entry(&format!("secret/{id}"))?;
        let secret = self.store.get(&entry).map_err(failed)?;
        Ok(secret.map(|secret| String::from_utf8_lossy(&secret).into_owned()))
    }

    /// Nothing is left of a secret that becomes empty.
    pub fn set(&self, id: &str, secret: &str) -> HostResult<()> {
        let entry = self.entry(&format!("secret/{id}"))?;
        let _names = self.names.lock();
        let mut ids = self.ids()?;
        ids.retain(|known| known != id);
        if secret.is_empty() {
            self.store.delete(&entry).map_err(failed)?;
        } else {
            self.store.set(&entry, secret.as_bytes()).map_err(failed)?;
            ids.push(id.to_owned());
            ids.sort_unstable();
        }
        let ids = ids.join("\n");
        let names = self.entry("names")?;
        self.store.set(&names, ids.as_bytes()).map_err(failed)
    }

    pub fn ids(&self) -> HostResult<Vec<String>> {
        let names = self.store.get(&self.entry("names")?).map_err(failed)?;
        let names = String::from_utf8_lossy(names.as_deref().map_or(&[], Vec::as_slice));
        Ok(names.lines().map(str::to_owned).collect())
    }
}
