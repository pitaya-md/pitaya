//! The keys and passwords that plugins ask to keep. They are in the keychain of the system, and all
//! plugins of a vault with the permission for it share them, as in Obsidian.

use std::sync::Arc;

use gpui::Global;
use parking_lot::Mutex;
use plugin_host::{HostError, HostResult};
use secrets::{Keychain, SecretError, SecretStore, services};
use vault::Vault;

/// Where secrets are kept. Tests set their own before [`init`](crate::init).
#[derive(Clone)]
pub struct SecretKeeper(pub Arc<dyn SecretStore>);

impl Global for SecretKeeper {}

impl SecretKeeper {
    pub(crate) fn of_the_system() -> Self {
        Self(Arc::new(Keychain::new(services::PLUGINS)))
    }
}

pub(crate) struct Secrets {
    vault: Vault,
    keeper: SecretKeeper,
    /// Held while the list of names changes, which is an entry of its own.
    names: Mutex<()>,
}

fn failed(error: SecretError) -> HostError {
    HostError::Failed(error.to_string())
}

impl Secrets {
    pub(crate) fn new(vault: Vault, keeper: SecretKeeper) -> Self {
        Self {
            vault,
            keeper,
            names: Mutex::default(),
        }
    }

    fn entry(&self, name: &str) -> HostResult<String> {
        let info = self.vault.info();
        let info = info.map_err(|error| HostError::Failed(error.to_string()))?;
        Ok(format!("{}/{name}", info.id))
    }

    pub(crate) fn get(&self, id: &str) -> HostResult<Option<String>> {
        let entry = self.entry(&format!("secret/{id}"))?;
        let secret = self.keeper.0.get(&entry).map_err(failed)?;
        Ok(secret.map(|secret| String::from_utf8_lossy(&secret).into_owned()))
    }

    /// Nothing is left of a secret that becomes empty.
    pub(crate) fn set(&self, id: &str, secret: &str) -> HostResult<()> {
        let entry = self.entry(&format!("secret/{id}"))?;
        let _names = self.names.lock();
        let mut ids = self.ids()?;
        ids.retain(|known| known != id);
        if secret.is_empty() {
            self.keeper.0.delete(&entry).map_err(failed)?;
        } else {
            self.keeper
                .0
                .set(&entry, secret.as_bytes())
                .map_err(failed)?;
            ids.push(id.to_owned());
            ids.sort_unstable();
        }
        let ids = ids.join("\n");
        let names = self.entry("names")?;
        self.keeper.0.set(&names, ids.as_bytes()).map_err(failed)
    }

    pub(crate) fn ids(&self) -> HostResult<Vec<String>> {
        let names = self.keeper.0.get(&self.entry("names")?).map_err(failed)?;
        let names = String::from_utf8_lossy(names.as_deref().map_or(&[], Vec::as_slice));
        Ok(names.lines().map(str::to_owned).collect())
    }
}
