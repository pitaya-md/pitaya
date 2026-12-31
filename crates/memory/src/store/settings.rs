use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use serde::{Deserialize, Serialize};
use vault::{CacheLock, StatePath, Vault, VaultPath, read_state_of};

use super::{Result, StoreError, session::Session};
use crate::{Access, AgentId, Grant, Reach, access::can_be_given};

const LOCAL_STATE: &str = "local.json";
const DEFAULT_FOLDER: &str = "Memory";

/// The switch of the feature and what each agent was given, for one vault on this device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    enabled: bool,
    folder: VaultPath,
    agents: BTreeMap<AgentId, Grant>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LocalState {
    agent_memory: Settings,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            folder: VaultPath::root()
                .resolve(DEFAULT_FOLDER)
                .unwrap_or_else(|_| VaultPath::root()),
            agents: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// Reads the switch and nothing else, so that a process can stop before it opens the vault.
    pub fn read(vault_folder: &Path) -> Result<Self> {
        let path = StatePath::parse(LOCAL_STATE)?;
        let state: Option<LocalState> = read_state_of(vault_folder, &path)?;
        Ok(state.unwrap_or_default().agent_memory)
    }

    pub fn is_on(&self) -> bool {
        self.enabled
    }

    pub fn memory_folder(&self) -> &VaultPath {
        &self.folder
    }

    /// The agents that are connected, and what each was given.
    pub fn agents(&self) -> &BTreeMap<AgentId, Grant> {
        &self.agents
    }

    /// What this agent may reach now. An agent that is not connected reaches nothing, not even the
    /// memories.
    pub fn access(&self, agent: &AgentId) -> Result<Access> {
        if !self.enabled {
            return Err(StoreError::Off);
        }
        let grant = self
            .agents
            .get(agent)
            .ok_or_else(|| StoreError::NotConnected(agent.clone()))?;
        Access::new(agent.clone(), self.folder.clone(), grant.clone())
            .ok_or(StoreError::InvalidFolder)
    }
}

/// Lets the connected agents use the memory of this vault on this device. The memory folder appears
/// with the first memory.
pub fn turn_on(vault: &Vault) -> Result<()> {
    let settings = Settings::read(vault.location())?;
    if !can_be_given(&settings.folder) {
        return Err(StoreError::InvalidFolder);
    }
    if !settings.enabled {
        change(vault, |settings| settings.enabled = true)?;
    }
    Ok(())
}

/// Stops agents at once and removes the index and everything else that can be made again. Memories,
/// changes, suggestions and what each agent was given stay.
pub fn turn_off(vault: &Vault) -> Result<()> {
    let settings = Settings::read(vault.location())?;
    if settings.enabled {
        let _lock = Session::lock(vault)?;
        change(vault, |settings| settings.enabled = false)?;
    }
    if can_be_given(&settings.folder) {
        Session::finish_interrupted(vault, settings.folder)?;
    }
    vault.remove_cache(&Session::cache_name()?)?;
    Ok(())
}

/// Chooses the folder for memories. Moves no notes.
pub fn set_memory_folder(vault: &Vault, folder: &VaultPath) -> Result<()> {
    if !can_be_given(folder) {
        return Err(StoreError::InvalidFolder);
    }
    let _lock = lock_while_on(vault)?;
    change(vault, |settings| settings.folder = folder.clone())
}

/// Keeps the settings with their folders when the vault changes. `follow` says where a folder is now,
/// or nothing when it is gone, and then no agent has it any more. Answers with those that were taken
/// from an agent. The folder of memories stays, because agents make it again.
pub fn follow_folders(
    vault: &Vault,
    follow: impl Fn(&VaultPath) -> Option<VaultPath>,
) -> Result<Vec<VaultPath>> {
    let follow = |folder: &VaultPath| follow(folder).filter(can_be_given);
    let _lock = lock_while_on(vault)?;
    let settings = Settings::read(vault.location())?;
    let grants = settings.agents.values();
    let given: BTreeSet<_> = grants.flat_map(Grant::named).collect();
    let mut known = given.iter().copied().chain([&settings.folder]);
    if known.all(|folder| follow(folder).as_ref() == Some(folder)) {
        return Ok(Vec::new());
    }
    change(vault, |settings| {
        if let Some(folder) = follow(&settings.folder) {
            settings.folder = folder;
        }
        for grant in settings.agents.values_mut() {
            if !grant.named().is_empty() {
                let folders: BTreeSet<_> = grant.named().iter().filter_map(follow).collect();
                grant.set_reach(Reach::These(folders.into_iter().collect()));
            }
        }
    })?;
    let gone = given.into_iter().filter(|folder| follow(folder).is_none());
    Ok(gone.cloned().collect())
}

/// Lets an agent in, or changes what it was given.
pub fn connect(vault: &Vault, agent: &AgentId, grant: &Grant) -> Result<()> {
    if !grant.named().iter().all(can_be_given) {
        return Err(StoreError::InvalidFolder);
    }
    let _lock = lock_while_on(vault)?;
    change(vault, |settings| {
        settings.agents.insert(agent.clone(), grant.clone());
    })
}

/// Takes all access from an agent at once. What it wrote and suggested stays.
pub fn disconnect(vault: &Vault, agent: &AgentId) -> Result<()> {
    let _lock = lock_while_on(vault)?;
    change(vault, |settings| {
        settings.agents.remove(agent);
    })
}

/// Waits for a write that runs, so that none ends after the access is gone.
fn lock_while_on(vault: &Vault) -> Result<Option<CacheLock>> {
    let is_on = Settings::read(vault.location())?.is_on();
    is_on.then(|| Session::lock(vault)).transpose()
}

fn change(vault: &Vault, mut change: impl FnMut(&mut Settings)) -> Result<()> {
    vault.update_state(&StatePath::parse(LOCAL_STATE)?, |state: &mut LocalState| {
        change(&mut state.agent_memory)
    })?;
    Ok(())
}
