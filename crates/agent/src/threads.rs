use language::tr;
use std::{collections::HashSet, sync::Arc};

use jiff::Timestamp;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use vault::{StatePath, StatePathError, Vault, VaultPath};

use crate::{Conversation, ThreadId};

const FOLDER: &str = ".pitaya/agent/threads";
const VERSION: u32 = 1;

/// The conversations of one vault on this device, one file for each. They never sync. A file that a
/// newer Pitaya wrote, or that cannot be read, stays as it is.
#[derive(Clone)]
pub struct Threads {
    vault: Vault,
    /// Held for each write, so that a turn that still runs does not bring back what was deleted.
    deleted: Arc<Mutex<HashSet<ThreadId>>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub id: ThreadId,
    pub title: String,
    pub changed: Timestamp,
}

#[derive(Debug, thiserror::Error)]
pub enum ThreadsError {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error("{}", tr!("a newer Pitaya wrote this conversation"))]
    Newer,
    #[error(transparent)]
    Path(#[from] StatePathError),
}

type Result<T> = std::result::Result<T, ThreadsError>;

#[derive(Serialize, Deserialize)]
struct Record {
    version: u32,
    #[serde(flatten)]
    conversation: Conversation,
}

#[derive(Deserialize)]
struct Version {
    version: u32,
}

impl Default for Record {
    fn default() -> Self {
        Self {
            version: VERSION,
            conversation: Conversation::default(),
        }
    }
}

impl Threads {
    pub fn new(vault: Vault) -> Self {
        Self {
            vault,
            deleted: Arc::default(),
        }
    }

    /// The last one first. Reads every file, and leaves out the ones that it cannot use.
    pub fn list(&self) -> Result<Vec<Summary>> {
        let folder = VaultPath::parse(FOLDER).map_err(StatePathError::from)?;
        let mut found = Vec::new();
        for path in self.vault.state_files(&folder)? {
            match self.record(&path) {
                Ok(Some(conversation)) => found.push(Summary {
                    id: conversation.id,
                    title: conversation.title(),
                    changed: conversation.changed,
                }),
                Ok(None) => {}
                Err(error) => log::warn!("a conversation cannot be read: {error}"),
            }
        }
        found.sort_by_key(|summary| std::cmp::Reverse(summary.changed));
        Ok(found)
    }

    pub fn read(&self, id: ThreadId) -> Result<Option<Conversation>> {
        self.record(&path(id)?)
    }

    fn record(&self, path: &StatePath) -> Result<Option<Conversation>> {
        // A newer file may not look like a record at all, so its version comes first.
        let Some(Version { version }) = self.vault.read_state(path)? else {
            return Ok(None);
        };
        if version > VERSION {
            return Err(ThreadsError::Newer);
        }
        let record: Option<Record> = self.vault.read_state(path)?;
        Ok(record.map(|record| record.conversation))
    }

    /// Writes the file in one step, without the text that came from notes. Does nothing for a
    /// conversation that was deleted here or in a clone of this.
    pub fn keep(&self, conversation: &Conversation) -> Result<()> {
        let deleted = self.deleted.lock();
        if deleted.contains(&conversation.id) {
            return Ok(());
        }
        let path = path(conversation.id)?;
        self.record(&path)?;
        let mut kept = conversation.clone();
        kept.forget_notes();
        self.vault.update_state(&path, |record: &mut Record| {
            record.conversation = kept.clone();
        })?;
        Ok(())
    }

    pub fn delete(&self, id: ThreadId) -> Result<()> {
        let mut deleted = self.deleted.lock();
        self.vault.remove_state(&path(id)?)?;
        deleted.insert(id);
        Ok(())
    }
}

fn path(id: ThreadId) -> Result<StatePath> {
    Ok(StatePath::parse(&format!("agent/threads/{id}.json"))?)
}
