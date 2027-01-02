use language::tr;
use std::{fmt, sync::Arc};

use serde::{Deserialize, Serialize};
use vault::VaultPath;

use crate::{AgentName, Reach};

/// Which connected agent a process works for. Pitaya writes it into the command that it gives to the
/// agent, so it does not depend on what the agent says about itself.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct AgentId(Arc<str>);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{}", tr!("the id of an agent has 1 to {MAX_AGENT_ID} lowercase letters, digits and \
                   hyphens"))]
pub struct InvalidAgentId;

const MAX_AGENT_ID: usize = 32;

impl AgentId {
    pub fn parse(text: &str) -> Result<Self, InvalidAgentId> {
        let is_allowed =
            |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
        ((1..=MAX_AGENT_ID).contains(&text.len()) && text.bytes().all(is_allowed))
            .then(|| Self(text.into()))
            .ok_or(InvalidAgentId)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for AgentId {
    type Error = InvalidAgentId;

    fn try_from(text: String) -> Result<Self, InvalidAgentId> {
        Self::parse(&text)
    }
}

impl From<AgentId> for String {
    fn from(id: AgentId) -> Self {
        id.0.as_ref().to_owned()
    }
}

/// What an agent may do in the folders that it was given.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    Read,
    /// It also proposes changes, which wait for the person.
    Suggest,
}

/// What the person gives one agent besides the memories. The default gives nothing more.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Grant {
    pub mode: Mode,
    folders: Vec<VaultPath>,
    /// Counts only without `folders`. An app that does not know it reads no folder at all, and one
    /// that then names some leaves this as it was.
    all_folders: bool,
}

impl Grant {
    pub fn new(mode: Mode, reach: Reach) -> Self {
        let mut grant = Self {
            mode,
            ..Self::default()
        };
        grant.set_reach(reach);
        grant
    }

    pub fn reach(&self) -> Reach {
        match self.all_folders && self.folders.is_empty() {
            true => Reach::All,
            false => Reach::These(self.folders.clone()),
        }
    }

    pub fn set_reach(&mut self, reach: Reach) {
        (self.all_folders, self.folders) = match reach {
            Reach::All => (true, Vec::new()),
            Reach::These(folders) => (false, folders),
        };
    }

    /// The folders by name. All of them have none.
    pub fn named(&self) -> &[VaultPath] {
        &self.folders
    }
}

/// What one agent may reach. Made from the settings of this device, and only while the feature is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    agent: AgentId,
    memory: VaultPath,
    mode: Mode,
    reach: Reach,
    /// Notes and folders that it may read, and that are in no settings.
    lent: Vec<VaultPath>,
}

impl Access {
    /// Returns nothing when a folder is the vault itself or belongs to Pitaya.
    pub fn new(agent: AgentId, memory: VaultPath, grant: Grant) -> Option<Self> {
        (can_be_given(&memory) && grant.folders.iter().all(can_be_given)).then_some(Self {
            agent,
            memory,
            mode: grant.mode,
            reach: grant.reach(),
            lent: Vec::new(),
        })
    }

    /// Lets the agent read these notes and what is in these folders too, for as long as this value is
    /// used. It cannot suggest anything there.
    pub fn reading_also(mut self, places: &[VaultPath]) -> Self {
        let places = places.iter().filter(|place| can_be_given(place));
        self.lent.extend(places.cloned());
        self
    }

    pub fn agent(&self) -> &AgentId {
        &self.agent
    }

    /// The author of what the agent writes.
    pub fn author(&self) -> AgentName {
        AgentName::from(&self.agent)
    }

    pub fn memory_folder(&self) -> &VaultPath {
        &self.memory
    }

    pub fn can_read(&self, path: &VaultPath) -> bool {
        self.is_given(path) || self.lent.iter().any(|place| path.is_within(place))
    }

    /// Whether the agent may read everything in this folder.
    pub fn can_read_all_of(&self, folder: &VaultPath) -> bool {
        let mut given = self.lent.iter().chain([&self.memory]);
        given.any(|given| folder.is_within(given))
            || (self.reach.covers(folder) && self.is_open(folder))
    }

    /// Whether the agent may propose a change to this note, or a new one there.
    pub fn can_suggest(&self, path: &VaultPath) -> bool {
        self.may_suggest() && self.is_given(path)
    }

    fn is_given(&self, path: &VaultPath) -> bool {
        let is_given = match &self.reach {
            Reach::All => !path.is_root() && self.is_open(path),
            Reach::These(folders) => folders.iter().any(|folder| contains(folder, path)),
        };
        is_given || self.can_write(path)
    }

    /// Hidden files are given only by name.
    fn is_open(&self, path: &VaultPath) -> bool {
        self.reach != Reach::All || !path.components().any(|name| name.starts_with('.'))
    }

    /// Elsewhere an agent can at most suggest.
    pub fn can_write(&self, path: &VaultPath) -> bool {
        contains(&self.memory, path)
    }

    pub fn may_suggest(&self) -> bool {
        self.mode == Mode::Suggest
    }
}

/// The vault itself and what belongs to Pitaya cannot be given.
pub fn can_be_given(folder: &VaultPath) -> bool {
    !folder.is_root() && !folder.is_config()
}

fn contains(folder: &VaultPath, path: &VaultPath) -> bool {
    path != folder && path.is_within(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(path: &str) -> VaultPath {
        VaultPath::parse(path).unwrap()
    }

    fn access(memory: VaultPath, folder: VaultPath) -> Option<Access> {
        let grant = Grant::new(Mode::Suggest, Reach::These(vec![folder]));
        Access::new(AgentId::parse("codex").unwrap(), memory, grant)
    }

    #[test]
    fn agents_reach_only_the_folders_they_were_given() {
        let access = access(path("Memory"), path("Work/Docs")).unwrap();
        assert!(access.can_write(&path("Memory/a.md")));
        assert!(access.can_read(&path("Work/Docs/a.md")));
        assert!(!access.can_write(&path("Work/Docs/a.md")));
        for outside in [
            "Diary.md",
            "Memory",
            "Memory2/a.md",
            "Work/a.md",
            ".pitaya/local.json",
        ] {
            assert!(!access.can_read(&path(outside)), "{outside}");
        }
    }

    #[test]
    fn all_folders_leave_out_pitaya_and_hidden_files() {
        let grant = Grant::new(Mode::Suggest, Reach::All);
        let access = Access::new(AgentId::parse("codex").unwrap(), path("Memory"), grant).unwrap();
        for given in ["Diary.md", "Work/Docs/a.md", "Memory/a.md"] {
            assert!(access.can_suggest(&path(given)), "{given}");
        }
        assert!(access.can_read_all_of(&path("Work")));
        for closed in [
            ".pitaya/a.md",
            ".PITAYA/a.md",
            ".trash/a.md",
            "Work/.old/a.md",
        ] {
            assert!(!access.can_read(&path(closed)), "{closed}");
        }
        assert!(!access.can_read_all_of(&path(".pitaya")));
        assert!(!access.can_read(&VaultPath::root()));
    }

    #[test]
    fn a_lent_note_can_be_read_and_nothing_beside_it() {
        let access = access(path("Memory"), path("Work")).unwrap();
        let access = access.reading_also(&[path("Diary/a.md"), VaultPath::root()]);
        assert!(access.can_read(&path("Diary/a.md")) && access.can_suggest(&path("Work/b.md")));
        assert!(!access.can_suggest(&path("Diary/a.md")));
        assert!(!access.can_read(&path("Diary/b.md")) && !access.can_read(&path("c.md")));
    }

    #[test]
    fn the_whole_vault_and_pitayas_folder_cannot_be_given() {
        assert_eq!(access(VaultPath::root(), path("Work")), None);
        assert_eq!(access(path("Memory"), VaultPath::root()), None);
        assert_eq!(access(path(".pitaya/x"), path("Work")), None);
    }
}
