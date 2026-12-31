use vault::{Blob, Result, Vault, VaultPath, WeakVault};

/// The vault as the engine sees it: open for each step on the disk, and not while the engine waits
/// for the network. A person can close the vault and open it again without waiting for a request.
pub(crate) struct BorrowedVault {
    vault: WeakVault,
    /// Keeps the vault open until something else does.
    owner: Option<Vault>,
}

impl BorrowedVault {
    pub fn new(vault: Vault) -> Self {
        Self {
            vault: vault.downgrade(),
            owner: Some(vault),
        }
    }

    pub fn take_owner(&mut self) -> Option<Vault> {
        self.owner.take()
    }

    pub fn get(&self) -> Result<Vault> {
        self.vault.upgrade()
    }

    pub fn read_bytes(&self, path: &VaultPath) -> Result<Blob> {
        self.get()?.read_bytes(path)
    }
}
