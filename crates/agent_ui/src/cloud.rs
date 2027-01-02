//! What the server of a vault knows about agents on other machines.

use gpui::App;
use jiff::Timestamp;
use memory::Reach;
use sync::{UserId, VaultId};
use sync_client::{
    AgentAccess, AgentChange, AgentFolders, AgentGrant, AgentMode, Client, VaultKeyAccess,
};
use sync_engine::link::{self, Server};
use sync_ui::{SyncAccount, SyncServices};
use vault::{Entry, Snapshot, Vault, VaultPath};

use crate::{agent_dialog::names, agent_memory::sentence};

/// The vault on its server, as the person who syncs it reaches it.
#[derive(Clone)]
pub(crate) struct Remote {
    client: Client,
    vault: VaultId,
}

pub(crate) struct Known {
    pub accesses: Vec<AgentAccess>,
    /// Whether an access can edit, reach all folders and change later.
    pub can_edit: bool,
    me: Option<UserId>,
    members: Vec<(UserId, String)>,
    /// What only some people can open. The server tells it only to who manages the vault.
    pub restricted: Vec<VaultPath>,
}

impl Known {
    /// Who made an access, unless it was this person. Only they can change it.
    pub fn other_creator(&self, access: &AgentAccess) -> Option<String> {
        let creator = access.created_by.as_ref();
        let creator = creator.filter(|creator| self.me.as_ref() != Some(*creator))?;
        let member = self.members.iter().find(|(id, _)| id == creator);
        Some(member.map_or_else(|| "another member".to_owned(), |(_, name)| name.clone()))
    }
}

pub(crate) fn on_server(folder: &VaultPath) -> String {
    format!("{}/", folder.as_str().trim_matches('/'))
}

pub(crate) fn parse(on_server: &str) -> Option<VaultPath> {
    VaultPath::parse(on_server.trim_matches('/')).ok()
}

pub(crate) fn folders_of(reach: &Reach) -> AgentFolders {
    match reach {
        Reach::All => AgentFolders::All,
        Reach::These(folders) => AgentFolders::These(folders.iter().map(on_server).collect()),
    }
}

pub(crate) fn reach_of(grant: &AgentGrant) -> Reach {
    match &grant.folders {
        AgentFolders::All => Reach::All,
        AgentFolders::These(folders) => {
            Reach::These(folders.iter().filter_map(|path| parse(path)).collect())
        }
    }
}

pub(crate) fn ago(at: Timestamp) -> String {
    let minutes = Timestamp::now().duration_since(at).as_mins();
    match minutes {
        ..2 => "just now".to_owned(),
        2..60 => format!("{minutes} minutes ago"),
        60..120 => "an hour ago".to_owned(),
        120..1440 => format!("{} hours ago", minutes / 60),
        1440..2880 => "yesterday".to_owned(),
        _ => format!("{} days ago", minutes / 1440),
    }
}

/// The folders of an access that are not in the vault. An access does not follow a renamed folder.
pub(crate) fn missing(access: &AgentAccess, files: &Snapshot) -> Option<String> {
    let Reach::These(mut folders) = reach_of(&access.grant) else {
        return None;
    };
    folders.retain(|path| !files.entry(path).is_some_and(Entry::is_folder));
    match folders.len() {
        0 => None,
        1 => Some(format!("Folder missing: {}", names(&folders))),
        _ => Some(format!("Folders missing: {}", names(&folders))),
    }
}

/// What an access may do and when an agent last did, in a few words.
pub(crate) fn state(access: &AgentAccess) -> String {
    let verb = match access.grant.mode {
        AgentMode::Read => "Reads",
        AgentMode::Edit => "Reads and edits",
        AgentMode::Unknown => "Needs a newer Pitaya to show what it does in",
    };
    let what = match reach_of(&access.grant) {
        Reach::All => format!("{verb} all folders"),
        Reach::These(folders) if folders.is_empty() => "Only the memories".to_owned(),
        Reach::These(folders) => format!("{verb} {}", names(&folders)),
    };
    let used = access.last_used_at.map_or_else(
        || "Not used yet".to_owned(),
        |at| format!("Used {}", ago(at)),
    );
    format!("{what} · {used}")
}

impl Remote {
    pub fn of(vault: &Vault, cx: &mut App) -> Result<Self, String> {
        let link = link::read(vault).map_err(|error| error.to_string())?;
        let Some(id) = link.vault.clone().filter(|_| link.is_enabled) else {
            return Err("Turn on sync for this vault first.".to_owned());
        };
        let server = match &link.server {
            Server::SelfHosted(url) => url.clone(),
            Server::Official => {
                let services = cx.try_global::<SyncServices>();
                let official = services.and_then(|services| services.official.clone());
                official.ok_or_else(|| "This build has no sync server.".to_owned())?
            }
        };
        let account = SyncAccount::of_person(&server, link.person.as_ref(), cx);
        Ok(Self {
            client: account.read(cx).client().clone(),
            vault: id,
        })
    }

    /// Nothing when the server has no agents.
    pub fn known(&self) -> Result<Option<Known>, String> {
        let known = || -> sync_client::Result<Known> {
            let overview = self.client.overview(&self.vault)?;
            let members = overview.members.items.into_iter();
            let rules = overview
                .rules
                .items
                .into_iter()
                .filter(|rule| rule.restricted);
            let restricted = rules.filter_map(|rule| parse(&rule.path));
            Ok(Known {
                can_edit: self.client.capabilities()?.agent_editing,
                accesses: self.client.agent_accesses(&self.vault)?,
                me: self.client.account()?.map(|account| account.user_id),
                members: members
                    .map(|member| (member.user_id, member.display_name))
                    .collect(),
                restricted: restricted.filter(|path| !path.is_config()).collect(),
            })
        };
        match known() {
            Ok(known) => Ok(Some(known)),
            Err(error) if error.is_unknown_request() => Ok(None),
            Err(error) => Err(sentence(&error).to_string()),
        }
    }

    /// The access, and the line that opens it. Nobody can see that line again.
    pub fn create(&self, grant: &AgentGrant) -> Result<sync_client::CreatedAgentAccess, String> {
        let key = match self.client.vault_key(&self.vault) {
            Ok(VaultKeyAccess::Open(key)) => key,
            Ok(_) => return Err("Open the vault key on this computer first.".to_owned()),
            Err(error) => return Err(sentence(&error).to_string()),
        };
        self.client
            .create_agent_access(&self.vault, grant, &key)
            .map_err(|error| sentence(&error).to_string())
    }

    pub fn change(&self, id: &str, change: &AgentChange) -> Result<AgentAccess, String> {
        self.client
            .change_agent_access(&self.vault, id, change)
            .map_err(|error| sentence(&error).to_string())
    }

    pub fn end(&self, id: &str) -> Result<(), String> {
        self.client
            .delete_agent_access(&self.vault, id)
            .map_err(|error| sentence(&error).to_string())
    }
}
