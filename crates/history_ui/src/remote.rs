use std::{sync::Arc, time::SystemTime};

use gpui::{App, Entity, Global};
use vault::{VaultPath, VersionHash};
use workspace::OpenVault;

/// A version of a note that is not on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteVersion {
    pub number: u64,
    pub saved: Option<SystemTime>,
    pub hash: Option<VersionHash>,
    pub author: Option<String>,
    pub device: Option<String>,
}

/// A deleted file that is still somewhere else than in the trash of this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteDeleted {
    pub path: VaultPath,
    pub deleted: Option<SystemTime>,
}

/// Where versions of notes are, other than on this computer. Its methods block.
pub trait RemoteVersions: Send + Sync {
    /// In no order. Empty for a note that is not there.
    fn versions(&self, note: &VaultPath) -> anyhow::Result<Vec<RemoteVersion>>;

    fn read(&self, note: &VaultPath, number: u64) -> anyhow::Result<String>;

    /// In no order. The trash of this computer can have some of them too.
    fn deleted(&self) -> anyhow::Result<Vec<RemoteDeleted>>;

    fn read_deleted(&self, file: &VaultPath) -> anyhow::Result<Vec<u8>>;

    /// Removes a deleted file with all its versions, which nobody can undo.
    fn erase(&self, file: &VaultPath) -> anyhow::Result<()>;
}

type FindRemote = fn(&Entity<OpenVault>, &App) -> Option<Box<dyn RemoteVersions>>;

/// Finds the other versions of the notes of a vault. Whoever syncs vaults sets it.
pub struct RemoteHistory(pub FindRemote);

impl Global for RemoteHistory {}

impl RemoteHistory {
    /// Nothing while the vault does not sync.
    pub(crate) fn of(open: &Entity<OpenVault>, cx: &App) -> Option<Arc<dyn RemoteVersions>> {
        let find = cx.try_global::<Self>()?.0;
        find(open, cx).map(Arc::from)
    }
}
