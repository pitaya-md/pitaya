use std::time::SystemTime;

use gpui::{App, Entity};
use history_ui::{RemoteDeleted, RemoteVersion, RemoteVersions};
use jiff::Timestamp;
use language::tr;
use sync::wire::FileVersion;
use sync_engine::ServerHistory;
use vault::{VaultPath, VersionHash};
use workspace::OpenVault;

use crate::VaultSync;

struct ServerVersions(ServerHistory);

/// Gives the history of a note the versions on the server, while the vault syncs.
pub(crate) fn of(open: &Entity<OpenVault>, cx: &App) -> Option<Box<dyn RemoteVersions>> {
    let sync = VaultSync::of_config(open.read(cx).config(), cx)?;
    let history = sync.read(cx).server_history()?;
    Some(Box::new(ServerVersions(history)))
}

impl RemoteVersions for ServerVersions {
    fn versions(&self, note: &VaultPath) -> anyhow::Result<Vec<RemoteVersion>> {
        let versions = self.0.versions(note)?;
        Ok(versions.into_iter().map(remote_version).collect())
    }

    fn read(&self, note: &VaultPath, number: u64) -> anyhow::Result<String> {
        Ok(String::from_utf8(self.0.read(note, number)?)?)
    }

    fn deleted(&self) -> anyhow::Result<Vec<RemoteDeleted>> {
        let deleted = self.0.deleted()?.into_iter().map(|(path, file)| {
            let deleted = file.updated_at.as_deref().and_then(moment);
            RemoteDeleted { path, deleted }
        });
        Ok(deleted.collect())
    }

    fn read_deleted(&self, file: &VaultPath) -> anyhow::Result<Vec<u8>> {
        let content = self.0.read_latest(file)?;
        anyhow::ensure!(
            !content.is_empty(),
            "the last version on the server is empty"
        );
        Ok(content)
    }

    fn erase(&self, file: &VaultPath) -> anyhow::Result<()> {
        anyhow::ensure!(self.0.erase(file)?, "the file exists again");
        Ok(())
    }
}

fn moment(text: &str) -> Option<SystemTime> {
    let time: Timestamp = text.parse().ok()?;
    Some(time.into())
}

fn remote_version(version: FileVersion) -> RemoteVersion {
    let hash = version.checksum.map(|hash| hash.to_string());
    RemoteVersion {
        number: version.version,
        saved: version.created_at.as_deref().and_then(moment),
        hash: hash.and_then(|hash| VersionHash::parse(&hash)),
        author: match version.author_deleted {
            true => Some(tr!("Deleted account").to_string()),
            false => version.author_name,
        },
        device: version.device_name,
    }
}
