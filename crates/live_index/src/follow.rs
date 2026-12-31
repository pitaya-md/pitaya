use std::sync::Arc;

use async_channel::{Receiver, Sender};
use futures::channel::oneshot;
use notes_index::{Index, IndexError, RenameReport, Snapshot, resume_rename};
use vault::{Vault, VaultEvent};

pub struct Update {
    pub snapshot: Snapshot,
    /// How many events the snapshot follows.
    pub followed: usize,
}

/// Keeps the index until the sender of the events is gone. It blocks on the disk, so it needs a
/// background thread. Only the newest update waits in the channel.
pub async fn follow(
    vault: Vault,
    files: vault::Snapshot,
    events: Receiver<Arc<VaultEvent>>,
    updates: Sender<Update>,
    resumed: oneshot::Sender<Option<RenameReport>>,
) {
    let report = resume_rename(&vault).unwrap_or_else(|error| {
        log::error!("an unfinished rename could not be finished: {error}");
        None
    });
    resumed.send(report).ok();
    if let Err(error) = keep_index(vault, &files, events, updates).await {
        log::error!("the index of the notes stopped: {error}");
    }
}

async fn keep_index(
    vault: Vault,
    files: &vault::Snapshot,
    events: Receiver<Arc<VaultEvent>>,
    updates: Sender<Update>,
) -> Result<(), IndexError> {
    let mut index = Index::open(vault, files)?;
    let mut followed = 0;
    let publish = |index: &mut Index, followed| {
        let snapshot = index.snapshot();
        updates.force_send(Update { snapshot, followed }).is_ok()
    };
    publish(&mut index, followed);
    loop {
        let has_more = index.read_batch();
        if !publish(&mut index, followed) {
            return Ok(());
        }
        if !has_more {
            if let Err(error) = index.save() {
                log::warn!("{error}");
            }
            let Ok(event) = events.recv().await else {
                return Ok(());
            };
            index.apply(&event);
            followed += 1;
        }
        while let Ok(event) = events.try_recv() {
            index.apply(&event);
            followed += 1;
        }
    }
}
