//! The side of an agent that runs away from the person's computer. It has the line of its access and
//! nothing else, so its session is never kept.

use language::tr;
use std::{fmt, str::FromStr, sync::Arc};

use base64ct::{Base64UrlUnpadded, Encoding};
use secrets::{MemorySecrets, Secret};
use serde::Deserialize;
use sync::{DeviceId, IdentityKey, SealedVaultKey, UserId, VaultId, VaultKey};
use thiserror::Error;

use crate::{
    AgentFolders, AgentMode, Client, ClientOptions, Clock, DeviceInfo, Error, Result, ServerUrl,
    Transport, VaultFiles,
    client::parse_json,
    session::{Session, Stored},
};

pub(crate) const LINE_VERSION: &str = "pitaya-agent-v1";
const SECRET_BYTES: usize = 32;

/// The line that the person copied into the agent's environment.
pub struct AgentLine {
    server: ServerUrl,
    id: String,
    auth: Secret,
    key: IdentityKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("this is not the line of an agent access"))]
pub struct InvalidAgentLine;

/// What the server says that an access reaches now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentReach {
    pub mode: AgentMode,
    pub folders: AgentFolders,
    pub memory_folder: String,
}

pub struct AgentSession {
    pub files: VaultFiles,
    pub reach: AgentReach,
}

#[derive(Deserialize)]
struct TokenBody {
    access_token: Secret,
    vault_id: String,
    #[serde(default)]
    mode: AgentMode,
    #[serde(default)]
    all_folders: bool,
    folders: Vec<String>,
    memory_folder: String,
    encrypted_vault_key: Secret,
}

impl AgentLine {
    /// The id of the access, which is also the device that its writes come from.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Exchanges the secret of the line for a session, which renews itself. The secret goes to the
    /// server, but the key that opens the vault does not.
    pub fn open(
        &self,
        transport: Arc<dyn Transport>,
        clock: Arc<dyn Clock>,
    ) -> Result<AgentSession> {
        let options = ClientOptions {
            server: self.server.clone(),
            device: DeviceInfo {
                name: "Agent".to_owned(),
                kind: "agent".to_owned(),
            },
            transport,
            secrets: Arc::new(MemorySecrets::default()),
            clock,
        };
        let client = Client::for_agent(options);
        client.update_stored(|stored| {
            *stored = Stored {
                device_id: DeviceId::new(&*self.id),
                session: None,
                removed_from: None,
                deleted_account: None,
            };
        })?;
        let answer = client
            .exchange_agent_secret(&self.auth)
            .map_err(|error| match error {
                error if error.is_unknown_request() => Error::NoAgentAccess,
                error => error,
            })?;
        let body: TokenBody = parse_json(&answer)?;
        let key = self.vault_key(body.encrypted_vault_key.expose())?;
        client.update_stored(|stored| {
            stored.session = Some(Session {
                access_token: body.access_token,
                refresh_token: self.auth.clone(),
                user_id: UserId::new(&*self.id),
                email: String::new(),
                display_name: None,
                identity_key: None,
            });
        })?;
        Ok(AgentSession {
            files: VaultFiles::new(client, VaultId::new(body.vault_id), key),
            reach: AgentReach {
                mode: body.mode,
                folders: match body.all_folders {
                    true => AgentFolders::All,
                    false => AgentFolders::These(body.folders),
                },
                memory_folder: body.memory_folder,
            },
        })
    }

    /// A private vault gives its key sealed to the agent. The server has the key of any other vault
    /// and sends it as it is, which is shorter than any sealed key.
    fn vault_key(&self, encoded: &str) -> Result<VaultKey> {
        if let Ok(key) = VaultKey::from_base64(encoded) {
            return Ok(key);
        }
        let sealed: SealedVaultKey = encoded
            .parse()
            .map_err(|_| Error::Crypto(sync::CryptoError::UnsupportedFormat))?;
        Ok(self.key.open_vault_key(&sealed)?)
    }
}

impl FromStr for AgentLine {
    type Err = InvalidAgentLine;

    fn from_str(line: &str) -> Result<Self, Self::Err> {
        let parts: Vec<_> = line.split_whitespace().collect();
        let [LINE_VERSION, server, id, auth, key] = parts[..] else {
            return Err(InvalidAgentLine);
        };
        let is_id = |byte: u8| byte.is_ascii_hexdigit() || byte == b'-';
        let secret = Base64UrlUnpadded::decode_vec(auth).map_err(|_| InvalidAgentLine)?;
        if !id.bytes().all(is_id) || secret.len() != SECRET_BYTES {
            return Err(InvalidAgentLine);
        }
        Ok(Self {
            server: server.parse().map_err(|_| InvalidAgentLine)?,
            id: id.to_owned(),
            auth: Secret::new(auth.to_owned()),
            key: IdentityKey::from_base64(key).map_err(|_| InvalidAgentLine)?,
        })
    }
}

impl fmt::Debug for AgentLine {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AgentLine")
            .field("server", &self.server)
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}
