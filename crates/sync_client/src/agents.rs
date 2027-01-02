//! Vault-scoped access for an agent that runs away from this computer.

use base64ct::{Base64, Base64UrlUnpadded, Encoding};
use getrandom::fill;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sync::{
    CryptoError, IdentityKey, UserId, VaultId, VaultKey,
    wire::{EncryptionMode, WireError},
};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{Client, Error, Method, Result, agent_session::LINE_VERSION, client::Call};

/// What an access lets its agent do in the folders that it reaches. In both, it writes memories.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentMode {
    #[default]
    Read,
    /// It also creates, changes, moves and deletes notes.
    Edit,
    /// Something that this app does not know yet. A server refuses it, so it never becomes another
    /// mode by accident.
    #[serde(other)]
    Unknown,
}

/// Which notes an access reaches besides the memories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentFolders {
    /// All that its creator reaches, with what comes later.
    All,
    /// Paths that end with a slash. None means only the memories.
    These(Vec<String>),
}

/// What a person decides about an access, now or later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentGrant {
    pub name: String,
    pub mode: AgentMode,
    pub folders: AgentFolders,
    pub memory_folder: String,
}

/// One access the server still accepts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentAccess {
    pub id: String,
    pub grant: AgentGrant,
    pub created_by: Option<UserId>,
    /// Nothing while no agent has used it.
    pub last_used_at: Option<Timestamp>,
}

/// The line the person pastes into the agent's environment. It holds the secret.
pub struct CreatedAgentAccess {
    pub access: AgentAccess,
    pub line: Zeroizing<String>,
}

/// An older server knows neither the mode nor all folders, so they go only when they say something.
#[derive(Serialize)]
struct CreateBody<'a> {
    id: &'a str,
    name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<AgentMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    all_folders: Option<bool>,
    folders: &'a [String],
    memory_folder: &'a str,
    auth_hash: String,
    public_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    encrypted_vault_key: Option<String>,
}

/// What a person changed in an access. The rest stays as the server has it, because another computer
/// may have changed it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentChange {
    pub name: Option<String>,
    pub mode: Option<AgentMode>,
    pub folders: Option<AgentFolders>,
    pub memory_folder: Option<String>,
}

impl AgentChange {
    pub fn between(before: &AgentGrant, after: &AgentGrant) -> Self {
        fn new<T: Clone + PartialEq>(before: &T, after: &T) -> Option<T> {
            (before != after).then(|| after.clone())
        }
        Self {
            name: new(&before.name, &after.name),
            mode: new(&before.mode, &after.mode),
            folders: new(&before.folders, &after.folders),
            memory_folder: new(&before.memory_folder, &after.memory_folder),
        }
    }

    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Serialize)]
struct ChangeBody<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<AgentMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    all_folders: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folders: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memory_folder: Option<&'a str>,
}

#[derive(Deserialize)]
struct AccessBody {
    id: String,
    name: String,
    #[serde(default)]
    mode: AgentMode,
    #[serde(default)]
    all_folders: bool,
    folders: Vec<String>,
    memory_folder: String,
    created_by: Option<String>,
    last_used_at: Option<String>,
}

impl AgentFolders {
    fn listed(&self) -> &[String] {
        match self {
            Self::All => &[],
            Self::These(folders) => folders,
        }
    }
}

impl Client {
    /// Creates an access and returns the line the agent uses. The key of a private vault is sealed to
    /// that access; the server has the key of any other vault.
    pub fn create_agent_access(
        &self,
        vault: &VaultId,
        grant: &AgentGrant,
        vault_key: &VaultKey,
    ) -> Result<CreatedAgentAccess> {
        let id = Uuid::new_v4().to_string();
        let mut auth = [0u8; 32];
        fill(&mut auth).map_err(|_| Error::Crypto(CryptoError::Randomness))?;
        let identity = IdentityKey::generate()?;
        let sealed = match self.vault(vault)?.encryption_mode {
            EncryptionMode::EndToEnd => Some(identity.public_key().seal_vault_key(vault_key)?),
            EncryptionMode::Managed => None,
        };
        let body = CreateBody {
            id: &id,
            name: &grant.name,
            mode: (grant.mode != AgentMode::Read).then_some(grant.mode),
            all_folders: (grant.folders == AgentFolders::All).then_some(true),
            folders: grant.folders.listed(),
            memory_folder: &grant.memory_folder,
            auth_hash: Base64::encode_string(&Sha256::digest(auth)),
            public_key: Base64::encode_string(identity.public_key().as_bytes()),
            encrypted_vault_key: sealed.map(|key| Base64::encode_string(key.as_bytes())),
        };
        let call = Call::new(
            Method::Post,
            format!("/vaults/v1/{}/agents/", vault.as_str()),
        )
        .json(&body);
        let created = self.read(call).map_err(|error| match error {
            error if error.is_unknown_request() => Error::NoAgentAccess,
            error => error,
        })?;
        let created: AccessBody = parse(&created)?;
        let line = format!(
            "{LINE_VERSION} {} {} {} {}",
            self.server().as_str(),
            created.id,
            Base64UrlUnpadded::encode_string(&auth),
            identity.to_base64().as_str()
        );
        Ok(CreatedAgentAccess {
            access: created.into(),
            line: Zeroizing::new(line),
        })
    }

    pub fn agent_accesses(&self, vault: &VaultId) -> Result<Vec<AgentAccess>> {
        let call = Call::new(
            Method::Get,
            format!("/vaults/v1/{}/agents/", vault.as_str()),
        );
        let list: Vec<AccessBody> = parse(&self.read(call)?)?;
        Ok(list.into_iter().map(Into::into).collect())
    }

    /// Changes what an access lets its agent do. The line of the agent stays the same.
    pub fn change_agent_access(
        &self,
        vault: &VaultId,
        id: &str,
        change: &AgentChange,
    ) -> Result<AgentAccess> {
        let folders = change.folders.as_ref();
        let body = ChangeBody {
            name: change.name.as_deref(),
            mode: change.mode,
            all_folders: folders.map(|folders| *folders == AgentFolders::All),
            folders: folders.map(AgentFolders::listed),
            memory_folder: change.memory_folder.as_deref(),
        };
        let call = Call::new(
            Method::Patch,
            format!("/vaults/v1/{}/agents/{id}", vault.as_str()),
        )
        .json(&body);
        let changed: AccessBody = parse(&self.read(call)?)?;
        Ok(changed.into())
    }

    pub fn delete_agent_access(&self, vault: &VaultId, id: &str) -> Result<()> {
        let call = Call::new(
            Method::Delete,
            format!("/vaults/v1/{}/agents/{id}", vault.as_str()),
        );
        self.run(call)
    }
}

impl From<AccessBody> for AgentAccess {
    fn from(body: AccessBody) -> Self {
        Self {
            id: body.id,
            grant: AgentGrant {
                name: body.name,
                mode: body.mode,
                folders: match body.all_folders {
                    true => AgentFolders::All,
                    false => AgentFolders::These(body.folders),
                },
                memory_folder: body.memory_folder,
            },
            created_by: body.created_by.map(UserId::new),
            last_used_at: body.last_used_at.and_then(|time| time.parse().ok()),
        }
    }
}

fn parse<T: serde::de::DeserializeOwned>(json: &[u8]) -> Result<T> {
    serde_json::from_slice(json).map_err(|error| Error::Unexpected(WireError::from(error)))
}
