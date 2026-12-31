//! Sealed payloads and frames of live collaboration.

use base64ct::{Base64, Encoding};
use serde::Deserialize;
use thiserror::Error;

use crate::{
    CryptoError, UserId, VaultId, VaultKey,
    crypto::{aead, secret::Secret},
    wire::{null_as_default, optional},
};

const KEY_INFO: &str = "cortex/collab/v1";
const ENVELOPE_VERSION: u8 = 1;

pub const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024 - 64;

/// Seals what collaborators send each other. The vault id is authenticated, the note's path is not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollabKey(Secret);

impl CollabKey {
    pub fn derive(vault_key: &VaultKey) -> Self {
        Self(vault_key.secret().derive(&[], KEY_INFO))
    }

    pub fn seal(&self, vault_id: &VaultId, payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
        Ok(self.seal_with_nonce(vault_id, payload, aead::random_nonce()?))
    }

    pub(crate) fn seal_with_nonce(
        &self,
        vault_id: &VaultId,
        payload: &[u8],
        nonce: aead::Nonce,
    ) -> Vec<u8> {
        let aad = associated_data(vault_id);
        aead::seal(&self.0, nonce, aad.as_bytes(), &[ENVELOPE_VERSION], payload)
    }

    pub fn open(&self, vault_id: &VaultId, envelope: &[u8]) -> Result<Vec<u8>, CryptoError> {
        match envelope {
            [ENVELOPE_VERSION, sealed @ ..] => {
                aead::open(&self.0, associated_data(vault_id).as_bytes(), sealed)
            }
            _ => Err(CryptoError::UnsupportedFormat),
        }
    }
}

fn associated_data(vault_id: &VaultId) -> String {
    format!("{KEY_INFO}:{vault_id}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameOp {
    SyncStep1 = 1,
    SyncStep2 = 2,
    Update = 3,
    Awareness = 4,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the collaboration frame is malformed")]
pub struct MalformedFrame;

impl TryFrom<u8> for FrameOp {
    type Error = MalformedFrame;

    fn try_from(op: u8) -> Result<Self, Self::Error> {
        match op {
            1 => Ok(Self::SyncStep1),
            2 => Ok(Self::SyncStep2),
            3 => Ok(Self::Update),
            4 => Ok(Self::Awareness),
            _ => Err(MalformedFrame),
        }
    }
}

pub fn encode_client_frame(op: FrameOp, payload: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(1 + payload.len());
    frame.push(op as u8);
    frame.extend_from_slice(payload);
    frame
}

/// `[op][sender length][sender][payload]`. The sender is empty for the initial state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerFrame<'a> {
    pub op: FrameOp,
    pub sender: &'a str,
    pub payload: &'a [u8],
}

impl<'a> ServerFrame<'a> {
    pub fn decode(bytes: &'a [u8]) -> Result<Self, MalformedFrame> {
        let [op, sender_len, rest @ ..] = bytes else {
            return Err(MalformedFrame);
        };
        let (sender, payload) = rest
            .split_at_checked(usize::from(*sender_len))
            .ok_or(MalformedFrame)?;
        Ok(Self {
            op: FrameOp::try_from(*op)?,
            sender: str::from_utf8(sender).map_err(|_| MalformedFrame)?,
            payload,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Peer {
    pub client_id: String,
    #[serde(default, deserialize_with = "optional")]
    pub user_id: Option<UserId>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub display_name: String,
    #[serde(default, deserialize_with = "optional")]
    pub avatar_url: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub can_write: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    Welcome {
        #[serde(default, deserialize_with = "optional")]
        client_id: Option<String>,
        #[serde(rename = "from")]
        me: Peer,
        #[serde(default, deserialize_with = "null_as_default")]
        up_to: u64,
        #[serde(default, deserialize_with = "null_as_default")]
        peers: Vec<Peer>,
    },
    Synced,
    PeerJoined {
        peer: Peer,
    },
    PeerLeft {
        client_id: String,
    },
    Ping,
    #[serde(other)]
    Unknown,
}

impl ControlMessage {
    pub fn parse(json: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(json)
    }
}

/// Asks the server to replace the stored updates up to `up_to` with one sealed state.
pub fn encode_compact_message(sealed_state: &[u8], up_to: u64) -> String {
    let data = Base64::encode_string(sealed_state);
    format!(r#"{{"type":"compact","data":"{data}","up_to":{up_to}}}"#)
}

/// Why a connection to the others in a note ended, or was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    Normal,
    Network,
    ServerShutdown,
    TooSlow,
    BufferFull,
    AccessChanged,
    RoomFull,
    /// The person has as many connections to notes as the server allows.
    TooMany,
    TooLarge,
    Subscription,
    Unauthorized,
    Forbidden,
}

impl CloseReason {
    /// What the code means with which the server closes a connection.
    pub fn from_code(code: u16) -> Self {
        match code {
            1000 => Self::Normal,
            1001 => Self::ServerShutdown,
            1008 => Self::RoomFull,
            1009 => Self::TooLarge,
            1013 => Self::BufferFull,
            4402 => Self::Subscription,
            4403 => Self::AccessChanged,
            4408 | 4429 => Self::TooSlow,
            _ => Self::Network,
        }
    }

    /// Whether it makes sense to connect again without anyone changing something.
    pub fn is_temporary(self) -> bool {
        match self {
            Self::Normal
            | Self::Network
            | Self::ServerShutdown
            | Self::TooSlow
            | Self::BufferFull
            | Self::TooMany
            | Self::AccessChanged => true,
            Self::RoomFull
            | Self::TooLarge
            | Self::Subscription
            | Self::Unauthorized
            | Self::Forbidden => false,
        }
    }
}
