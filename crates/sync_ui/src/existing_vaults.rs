//! The vaults on a server that a folder can be combined with.

use std::path::Path;

use gpui::{App, AppContext, SharedString, Task};
use language::{Text, tr};
use sync::{
    Role, TeamId, VaultId,
    wire::{RemoteVault, Team},
};
use sync_client::{Client, Result};

use crate::{
    SyncAccount,
    account_vaults::folders_that_sync,
    start::{Way, contents, facts, people, way_into},
    vault_choice::is_empty,
};

pub(crate) struct ExistingVaults {
    pub groups: Vec<Group>,
}

pub(crate) struct Group {
    pub title: SharedString,
    pub vaults: Vec<Existing>,
}

pub(crate) struct Existing {
    pub vault: RemoteVault,
    /// Why this folder cannot be combined with it.
    pub obstacle: Option<Text>,
}

impl Existing {
    fn new(vault: RemoteVault, is_here: bool) -> Self {
        let obstacle = match way_into(&vault) {
            _ if is_here => Some(tr!("Already syncs with another folder here")),
            Some(Way::Wait) => Some(tr!("Waits until a member gives you access")),
            Some(Way::Lost) => Some(tr!("Nobody has the key that opens it")),
            Some(Way::Download) | None => None,
        };
        Self { vault, obstacle }
    }

    pub fn detail(&self) -> String {
        if let Some(obstacle) = self.obstacle {
            return obstacle.to_string();
        }
        if is_empty(&self.vault) {
            return tr!("Nothing in it yet").to_string();
        }
        let [notes, changed] = contents(&self.vault);
        facts([people(&self.vault), notes, changed])
    }

    pub fn is_read_only(&self) -> bool {
        !matches!(self.vault.role, Role::Owner | Role::Admin | Role::Editor)
    }
}

impl ExistingVaults {
    /// The own ones first, then those of each team, then what other people share.
    fn new(vaults: Vec<RemoteVault>, teams: &[Team], is_here: impl Fn(&VaultId) -> bool) -> Self {
        let mut own = Vec::new();
        let mut shared = Vec::new();
        let mut of_teams: Vec<(TeamId, Vec<Existing>)> = Vec::new();
        for vault in vaults {
            let is_here = is_here(&vault.id);
            let team = vault.team_id.clone();
            let vault = Existing::new(vault, is_here);
            match team {
                Some(team) => match of_teams.iter_mut().find(|(known, _)| *known == team) {
                    Some((_, vaults)) => vaults.push(vault),
                    None => of_teams.push((team, vec![vault])),
                },
                None if vault.vault.role == Role::Owner => own.push(vault),
                None => shared.push(vault),
            }
        }
        let of_teams = of_teams.into_iter().map(|(id, vaults)| {
            let team = teams.iter().find(|team| team.id == id);
            let title = team.map_or(tr!("Team").into(), |team| team.name.clone().into());
            Group { title, vaults }
        });
        let own = Group {
            title: tr!("Yours").into(),
            vaults: own,
        };
        let shared = Group {
            title: tr!("Shared with You").into(),
            vaults: shared,
        };
        let groups = [own].into_iter().chain(of_teams).chain([shared]);
        Self {
            groups: groups.filter(|group| !group.vaults.is_empty()).collect(),
        }
    }

    /// `folder` is the one that is to be combined.
    pub fn load(account: &SyncAccount, folder: &Path, cx: &App) -> Task<Result<Self>> {
        let client = account.client().clone();
        let server = account.server().clone();
        let folders = folders_that_sync(cx);
        let folder = folder.to_owned();
        cx.background_spawn(async move {
            let vaults = client.vaults_with_summary()?;
            let teams = teams_of(&client, &vaults);
            let folders = folders.await;
            let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
            let folder = real(&folder);
            Ok(Self::new(vaults, &teams, |vault| {
                let here = folders.get(&(server.clone(), vault.clone()));
                here.is_some_and(|here| real(&here.path) != folder)
            }))
        })
    }

    pub fn iter(&self) -> impl Iterator<Item = &Existing> + Clone {
        self.groups.iter().flat_map(|group| &group.vaults)
    }

    pub fn get(&self, id: &VaultId) -> Option<&Existing> {
        self.iter().find(|existing| existing.vault.id == *id)
    }

    /// The only vault with this name that the folder could be, when the person writes in it.
    pub fn namesake(&self, name: &str) -> Option<&Existing> {
        let name = name.trim().to_lowercase();
        let mut same = self.iter().filter(|existing| {
            existing.obstacle.is_none()
                && !existing.is_read_only()
                && !is_empty(&existing.vault)
                && existing.vault.name.trim().to_lowercase() == name
        });
        same.next().filter(|_| same.next().is_none())
    }
}

/// The names of the teams only label the list, so it shows without them too.
pub(crate) fn teams_of(client: &Client, vaults: &[RemoteVault]) -> Vec<Team> {
    if vaults.iter().all(|vault| vault.team_id.is_none()) {
        return Vec::new();
    }
    match client.teams() {
        Ok(teams) => teams.items,
        Err(error) => {
            log::warn!("the teams have no names in the list of vaults: {error}");
            Vec::new()
        }
    }
}
