use serde::{Deserialize, Serialize};

use super::{WireError, optional};
use crate::{ContentHash, SyncPath, UserId};

const MAX_HEADER_LEN: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BatchRequest {
    items: Vec<BatchItem>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct BatchItem {
    path: String,
    version: u64,
}

impl BatchRequest {
    /// `None` as a version asks for the current one.
    pub fn new<'a>(files: impl IntoIterator<Item = (&'a SyncPath, Option<u64>)>) -> Self {
        Self {
            items: files
                .into_iter()
                .map(|(path, version)| BatchItem {
                    path: path.as_str().to_owned(),
                    version: version.unwrap_or(0),
                })
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchStatus {
    Ok,
    NotFound,
    Forbidden,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchFrame {
    pub path: SyncPath,
    pub version: u64,
    pub status: BatchStatus,
    pub snapshot_id: Option<String>,
    pub checksum: Option<ContentHash>,
    pub size: u64,
    pub created_by: Option<UserId>,
    pub created_at: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Deserialize)]
struct Header {
    path: String,
    version: u64,
    status: BatchStatus,
    #[serde(default, deserialize_with = "optional")]
    snapshot_id: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    checksum: Option<ContentHash>,
    #[serde(default)]
    size_bytes: Option<u64>,
    #[serde(default, deserialize_with = "optional")]
    created_by: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    created_at: Option<String>,
}

/// Decodes `[u32 header length][JSON header][u64 body length][body]` frames as they arrive.
pub struct BatchDecoder {
    max_body_len: usize,
    state: State,
    pending: Vec<u8>,
}

enum State {
    HeaderLen,
    Header(usize),
    BodyLen(Header),
    Body(Header, usize),
}

impl BatchDecoder {
    pub fn new(max_body_len: usize) -> Self {
        Self {
            max_body_len,
            state: State::HeaderLen,
            pending: Vec::new(),
        }
    }

    /// Takes bytes from the front of `input` until a frame is complete or `input` is empty. Call it
    /// again with the rest of `input` after each frame.
    pub fn decode(&mut self, input: &mut &[u8]) -> Result<Option<BatchFrame>, WireError> {
        loop {
            let wanted = match &self.state {
                State::HeaderLen => size_of::<u32>(),
                State::Header(len) | State::Body(_, len) => *len,
                State::BodyLen(_) => size_of::<u64>(),
            };
            let taken = input.len().min(wanted - self.pending.len());
            self.pending.extend_from_slice(&input[..taken]);
            *input = &input[taken..];
            if self.pending.len() < wanted {
                return Ok(None);
            }
            let bytes = std::mem::take(&mut self.pending);
            self.state = match std::mem::replace(&mut self.state, State::HeaderLen) {
                State::HeaderLen => State::Header(read_len(&bytes, MAX_HEADER_LEN)?),
                State::Header(_) => State::BodyLen(serde_json::from_slice(&bytes)?),
                State::BodyLen(header) => {
                    let len = read_len(&bytes, self.max_body_len)?;
                    self.pending.reserve_exact(len);
                    State::Body(header, len)
                }
                State::Body(header, len) => {
                    return Ok(Some(BatchFrame {
                        path: header.path.parse()?,
                        version: header.version,
                        status: header.status,
                        snapshot_id: header.snapshot_id,
                        checksum: header.checksum,
                        size: header.size_bytes.unwrap_or(len as u64),
                        created_by: header.created_by,
                        created_at: header.created_at,
                        body: bytes,
                    }));
                }
            };
        }
    }

    /// Fails when the response stopped in the middle of a frame.
    pub fn finish(self) -> Result<(), WireError> {
        match self.state {
            State::HeaderLen if self.pending.is_empty() => Ok(()),
            _ => Err(WireError::Truncated),
        }
    }
}

fn read_len(big_endian: &[u8], max: usize) -> Result<usize, WireError> {
    let len = big_endian
        .iter()
        .fold(0_u64, |len, &byte| (len << 8) | u64::from(byte));
    usize::try_from(len)
        .ok()
        .filter(|&len| len <= max)
        .ok_or(WireError::FrameTooLarge)
}
