//! Which vault on which server a folder belongs to. It is kept in `.pitaya/sync.json`, which the
//! other clients read too.

use language::tr;
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use sync::{
    SyncPreferences, SyncRules, TeamId, UserId, VaultId, VaultKey,
    wire::{EncryptionMode, RemoteVault},
};
use sync_client::{
    Client, Error as ServerError, InvalidServerUrl, NewVault, ServerUrl, VaultFiles, VaultKeyAccess,
};
use thiserror::Error;
use uuid::Uuid;
use vault::{StatePath, StatePathError, Vault, read_state_of};

use crate::store::Store;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    /// The vault on the server. While the first upload is being prepared, sync is not enabled yet.
    pub vault: Option<VaultId>,
    pub server: Server,
    /// Who syncs the vault here. Folders from before there could be several accounts do not say it,
    /// and belong to the first account of the server.
    pub person: Option<UserId>,
    pub is_enabled: bool,
    pub preferences: SyncPreferences,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Server {
    /// Its address comes from the configuration of the app.
    Official,
    SelfHosted(ServerUrl),
}

#[derive(Debug, Error)]
pub enum LinkError {
    #[error("{}", tr!("the vault is linked already"))]
    AlreadyLinked,
    #[error("{}", tr!("the vault is not linked"))]
    NotLinked,
    #[error("{}", tr!("the vault is linked to another server"))]
    OtherServer,
    /// Another member has to share the key first.
    #[error("{}", tr!("the key of the vault was not shared with this account yet"))]
    WaitingForKey,
    #[error(
        "{}", tr!("nobody can open the notes of this vault on the server any more. Your notes on \
                   this computer are safe. To sync them, make a new vault on the server"))]
    KeyLost,
    #[error(transparent)]
    InvalidServer(#[from] InvalidServerUrl),
    #[error(transparent)]
    Server(#[from] ServerError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    State(#[from] StatePathError),
    #[error("{}", tr!("what is excluded could not change: {error}", error = .0))]
    Records(Box<crate::Error>),
}

type Result<T, E = LinkError> = std::result::Result<T, E>;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SyncFile {
    config: Config,
    #[serde(deserialize_with = "null_as_default")]
    preferences: SyncPreferences,
}

/// The phone writes `null` until the person chooses something.
fn null_as_default<'de, D: Deserializer<'de>>(value: D) -> Result<SyncPreferences, D::Error> {
    Ok(Option::deserialize(value)?.unwrap_or_default())
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Config {
    enabled: bool,
    remote_vault_id: Option<VaultId>,
    self_hosted: bool,
    server_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<LinkedAccount>,
}

/// Counts only for the vault that it names, because a version of the app that does not know it leaves
/// it in the file when it links the folder to another vault.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LinkedAccount {
    user_id: UserId,
    vault_id: VaultId,
}

impl Config {
    fn person(&self) -> Option<&UserId> {
        let account = self.account.as_ref()?;
        (self.remote_vault_id.as_ref() == Some(&account.vault_id)).then_some(&account.user_id)
    }

    fn set_vault(&mut self, vault: &VaultId, person: &UserId) {
        self.remote_vault_id = Some(vault.clone());
        self.account = Some(LinkedAccount {
            user_id: person.clone(),
            vault_id: vault.clone(),
        });
    }

    fn server(&self) -> Result<Server> {
        match &self.server_url {
            Some(url) if self.self_hosted => Ok(Server::SelfHosted(url.parse()?)),
            None if self.self_hosted => Err(InvalidServerUrl::NotAUrl.into()),
            _ => Ok(Server::Official),
        }
    }

    fn set_server(&mut self, server: &Server) {
        self.self_hosted = matches!(server, Server::SelfHosted(_));
        if let Server::SelfHosted(url) = server {
            self.server_url = Some(url.to_string());
        }
    }
}

impl Server {
    /// The address, where `official` is the one that the app is configured with.
    pub fn url<'a>(&'a self, official: &'a ServerUrl) -> &'a ServerUrl {
        match self {
            Self::Official => official,
            Self::SelfHosted(url) => url,
        }
    }
}

fn file() -> Result<StatePath> {
    Ok(StatePath::parse("sync.json")?)
}

fn update<R>(vault: &Vault, update: impl FnMut(&mut SyncFile) -> R) -> Result<R> {
    Ok(vault.update_state(&file()?, update)?)
}

pub fn read(vault: &Vault) -> Result<Link> {
    link_of(vault.read_state(&file()?)?)
}

/// Reads the link of a folder without opening its vault, which may be open somewhere else.
pub fn read_folder(folder: &Path) -> Result<Link> {
    link_of(read_state_of(folder, &file()?)?)
}

fn link_of(state: Option<SyncFile>) -> Result<Link> {
    let state = state.unwrap_or_default();
    Ok(Link {
        server: state.config.server()?,
        person: state.config.person().cloned(),
        vault: state
            .config
            .remote_vault_id
            .filter(|id| !id.as_str().is_empty()),
        is_enabled: state.config.enabled,
        preferences: state.preferences,
    })
}

/// For a vault that is not on the server yet.
pub fn new_id() -> VaultId {
    VaultId::new(Uuid::new_v4().to_string())
}

/// Puts a vault that exists only here on the server that `client` is signed in to. When it stops
/// half way, doing it again goes on with the same vault on the server, unless that one keeps its key
/// in another way than `mode` asks for. A vault of a `team` needs someone who manages that team.
pub fn create(
    vault: &Vault,
    client: &Client,
    server: &Server,
    name: &str,
    mode: EncryptionMode,
    team: Option<&TeamId>,
) -> Result<VaultFiles> {
    let link = read(vault)?;
    if link.is_enabled && link.vault.is_some() {
        return Err(LinkError::AlreadyLinked);
    }
    let person = person_of(client)?;
    let known = link.vault.filter(|_| link.server == *server);
    let known = known.map(|id| match client.vault(&id) {
        Ok(remote) => Ok((remote.encryption_mode == mode).then_some((id, Some(remote)))),
        Err(ServerError::NotFound | ServerError::NoAccess(_)) => Ok(Some((id, None))),
        Err(error) => Err(error),
    });
    let (id, remote) = known
        .transpose()?
        .flatten()
        .unwrap_or_else(|| (new_id(), None));
    update(vault, |state| {
        state.config.set_server(server);
        state.config.enabled = false;
        state.config.set_vault(&id, &person);
    })?;
    let remote = match remote {
        Some(remote) => remote,
        None => client.create_vault(&NewVault {
            id: &id,
            name,
            encryption_mode: mode,
            team,
        })?,
    };
    let key = open_key(client, &remote)?;
    enable(vault, &id)?;
    Ok(VaultFiles::new(client.only_for(person), id, key))
}

/// Links a folder to a `new` vault instead of the one it syncs `from`, which stays on the server as it
/// is. Until the new one is ready, nothing changes here, and doing it again with the same id goes on
/// with the same vault. The engine starts over when it opens the folder with another vault.
pub fn replace(vault: &Vault, client: &Client, from: &VaultId, new: &NewVault<'_>) -> Result<()> {
    let is_linked = |id: Option<&VaultId>, is_enabled: bool| is_enabled && id == Some(from);
    let link = read(vault)?;
    if !is_linked(link.vault.as_ref(), link.is_enabled) {
        return Err(LinkError::NotLinked);
    }
    let person = person_of(client)?;
    let remote = match client.vault(new.id) {
        Err(ServerError::NotFound | ServerError::NoAccess(_)) => client.create_vault(new)?,
        known => known?,
    };
    open_key(client, &remote)?;
    let has_changed = update(vault, |state| {
        let is_same = is_linked(state.config.remote_vault_id.as_ref(), state.config.enabled);
        if is_same {
            state.config.set_vault(new.id, &person);
        }
        is_same
    })?;
    has_changed.then_some(()).ok_or(LinkError::NotLinked)
}

/// Connects a folder, usually an empty one, to a vault that is on the server. Files that both have
/// are merged.
pub fn join(
    vault: &Vault,
    client: &Client,
    server: &Server,
    remote: &VaultId,
) -> Result<VaultFiles> {
    let link = read(vault)?;
    let is_same = link.server == *server && link.vault.as_ref() == Some(remote);
    if link.is_enabled && link.vault.is_some() && !is_same {
        return Err(LinkError::AlreadyLinked);
    }
    let person = person_of(client)?;
    let key = open_key(client, &client.vault(remote)?)?;
    update(vault, |state| {
        state.config.set_server(server);
        state.config.set_vault(remote, &person);
        state.config.enabled = true;
    })?;
    Ok(VaultFiles::new(
        client.only_for(person),
        remote.clone(),
        key,
    ))
}

/// Opens the vault that a folder is linked to, such as when the app starts. It does not take the
/// folder, which can be closed while the server answers. A folder of one person never opens for
/// another one, and what is open stays with whoever opened it.
pub fn open(link: &Link, client: &Client, official: &ServerUrl) -> Result<VaultFiles> {
    let id = link.vault.clone().ok_or(LinkError::NotLinked)?;
    if link.server.url(official) != client.server() {
        return Err(LinkError::OtherServer);
    }
    let person = match &link.person {
        Some(person) => person.clone(),
        None => person_of(client)?,
    };
    let client = client.only_for(person);
    let key = open_key(&client, &client.vault(&id)?)?;
    Ok(VaultFiles::new(client, id, key))
}

fn person_of(client: &Client) -> Result<UserId> {
    let account = client.account()?.ok_or(ServerError::SignedOut)?;
    Ok(account.user_id)
}

fn open_key(client: &Client, remote: &RemoteVault) -> Result<VaultKey> {
    match client.vault_key_of(remote)? {
        VaultKeyAccess::Open(key) => Ok(key),
        VaultKeyAccess::Unset => Ok(client.create_vault_key(&remote.id)?),
        VaultKeyAccess::Waiting => Err(LinkError::WaitingForKey),
        VaultKeyAccess::Lost => Err(LinkError::KeyLost),
    }
}

fn enable(vault: &Vault, id: &VaultId) -> Result<()> {
    let is_enabled = update(vault, |state| {
        state.config.enabled = state.config.remote_vault_id.as_ref() == Some(id);
        state.config.enabled
    })?;
    if is_enabled {
        Ok(())
    } else {
        Err(LinkError::NotLinked)
    }
}

/// The texts of notes that wait to be sent stay only while sync is on. Call it when the engine has
/// ended.
pub fn forget_starts(vault: &Vault) {
    if Store::exists(vault)
        && let Err(error) = Store::open(vault).and_then(|mut store| store.forget_starts())
    {
        log::warn!("the texts kept for merges stay in the sync state: {error}");
    }
}

pub fn set_enabled(vault: &Vault, is_enabled: bool) -> Result<()> {
    update(vault, |state| state.config.enabled = is_enabled)
}

/// What happens to an excluded file concerns no other device. So the records of these files change
/// here too, because no engine may be running, and a file that is missing later counts as unknown
/// and not as deleted.
pub fn set_preferences(vault: &Vault, preferences: &SyncPreferences) -> Result<()> {
    if Store::exists(vault) {
        let known = SyncRules::new(read(vault)?.preferences);
        let rules = SyncRules::new(preferences.clone());
        let is_out = |path: &str| known.ignores_file(path) || rules.ignores_file(path);
        Store::open(vault)
            .and_then(|mut store| store.doubt_files(|path| is_out(path.as_str())))
            .map_err(|error| LinkError::Records(Box::new(error)))?;
    }
    update(vault, |state| {
        state.preferences = preferences.clone().normalized();
    })
}

/// Ends the link. Every file stays, here and on the server.
pub fn unlink(vault: &Vault) -> Result<()> {
    update(vault, |state| {
        state.config.enabled = false;
        state.config.remote_vault_id = None;
        state.config.account = None;
    })
}

/// Chooses another server. The folder is linked to no vault on it until [`create`] or [`join`].
pub fn change_server(vault: &Vault, server: &Server) -> Result<()> {
    update(vault, |state| {
        if state.config.server().ok().as_ref() != Some(server) {
            state.config.set_server(server);
            state.config.enabled = false;
            state.config.remote_vault_id = None;
            state.config.account = None;
        }
    })
}
