use serde::{Deserialize, Deserializer};

use super::{Listing, Rejected, WireError, null_as_default, optional};
use crate::{ContentHash, DeviceId, EventId, SyncPath, UserId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteFile {
    pub path: SyncPath,
    pub checksum: Option<ContentHash>,
    pub version: u64,
    pub snapshot_id: Option<String>,
    pub deleted: bool,
    pub size: Option<u64>,
    pub content_type: Option<String>,
    pub created_at: Option<String>,
    pub created_by: Option<UserId>,
    pub updated_at: Option<String>,
    pub last_modified_by: Option<UserId>,
    pub last_device_id: Option<DeviceId>,
}

#[derive(Deserialize)]
struct RawFile {
    file_path: String,
    #[serde(default, deserialize_with = "optional")]
    checksum: Option<String>,
    version: u64,
    #[serde(default, deserialize_with = "optional")]
    snapshot_id: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    deleted: bool,
    #[serde(default)]
    size_bytes: Option<u64>,
    #[serde(default, deserialize_with = "optional")]
    content_type: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    created_at: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    created_by: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    updated_at: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    last_modified_by: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    last_device_id: Option<DeviceId>,
}

impl RawFile {
    fn parse(self) -> Result<RemoteFile, Rejected> {
        let checked = || {
            let path = self.file_path.parse()?;
            let checksum = self.checksum.as_deref().map(str::parse).transpose()?;
            Ok((path, checksum))
        };
        match checked() {
            Ok((path, checksum)) => Ok(RemoteFile {
                path,
                checksum,
                version: self.version,
                snapshot_id: self.snapshot_id,
                deleted: self.deleted,
                size: self.size_bytes,
                content_type: self.content_type,
                created_at: self.created_at,
                created_by: self.created_by,
                updated_at: self.updated_at,
                last_modified_by: self.last_modified_by,
                last_device_id: self.last_device_id,
            }),
            Err(reason) => Err(Rejected {
                key: self.file_path,
                reason,
            }),
        }
    }
}

pub fn parse_file_list(json: &[u8]) -> Result<Listing<RemoteFile>, WireError> {
    let files: Vec<RawFile> = serde_json::from_slice(json)?;
    Ok(Listing::collect(files.into_iter().map(RawFile::parse)))
}

pub fn parse_file(json: &[u8]) -> Result<RemoteFile, WireError> {
    let file: RawFile = serde_json::from_slice(json)?;
    file.parse().map_err(|rejected| rejected.reason)
}

/// What the server recorded after an upload or a rename.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct WriteResult {
    pub version: u64,
    #[serde(default, deserialize_with = "optional")]
    pub snapshot_id: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub created_at: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub created_by: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    pub updated_at: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub last_modified_by: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    pub last_device_id: Option<DeviceId>,
}

pub fn parse_write_result(json: &[u8]) -> Result<WriteResult, WireError> {
    Ok(serde_json::from_slice(json)?)
}

/// One entry of a file's version history.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct FileVersion {
    pub snapshot_id: String,
    pub version: u64,
    #[serde(default, rename = "size_bytes")]
    pub size: Option<u64>,
    #[serde(default, deserialize_with = "optional")]
    pub checksum: Option<ContentHash>,
    #[serde(default, deserialize_with = "optional")]
    pub author_id: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    pub author_name: Option<String>,
    /// Whether the author deleted the account. The name is then the one of the server.
    #[serde(default, deserialize_with = "null_as_default")]
    pub author_deleted: bool,
    #[serde(default, deserialize_with = "optional")]
    pub author_avatar_url: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub device_id: Option<DeviceId>,
    #[serde(default, deserialize_with = "optional")]
    pub device_name: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    pub created_at: Option<String>,
    /// Whether a cleanup took its content. The entry stays, so that the numbers have no gap.
    #[serde(default, rename = "purged", deserialize_with = "null_as_default")]
    pub is_purged: bool,
}

pub fn parse_history(json: &[u8]) -> Result<Vec<FileVersion>, WireError> {
    Ok(serde_json::from_slice(json)?)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteChangeKind {
    Created,
    Updated,
    Deleted,
    Renamed { from: Option<SyncPath> },
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteChange {
    pub id: Option<EventId>,
    pub kind: RemoteChangeKind,
    pub path: SyncPath,
    pub version: u64,
    pub actor_id: Option<UserId>,
    pub device_id: Option<DeviceId>,
    pub created_at: Option<String>,
}

#[derive(Deserialize)]
struct RawChange {
    #[serde(default, deserialize_with = "event_id")]
    id: Option<EventId>,
    #[serde(default, deserialize_with = "null_as_default")]
    event_type: String,
    file_path: String,
    version: u64,
    #[serde(default, deserialize_with = "optional")]
    actor_id: Option<UserId>,
    #[serde(default, deserialize_with = "optional")]
    device_id: Option<DeviceId>,
    #[serde(default, deserialize_with = "optional")]
    created_at: Option<String>,
    #[serde(default, deserialize_with = "optional")]
    old_path: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    metadata: RawChangeMetadata,
}

#[derive(Default, Deserialize)]
struct RawChangeMetadata {
    #[serde(default, deserialize_with = "optional")]
    old_path: Option<String>,
}

fn event_id<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<EventId>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum RawId {
        Number(u64),
        Text(String),
    }
    match Option::<RawId>::deserialize(deserializer)? {
        None => Ok(None),
        Some(RawId::Number(id)) => Ok(Some(EventId(id))),
        Some(RawId::Text(text)) if text.is_empty() => Ok(None),
        Some(RawId::Text(text)) => text.parse().map(Some).map_err(serde::de::Error::custom),
    }
}

impl RawChange {
    fn parse(self) -> Result<RemoteChange, Rejected> {
        let checked = || {
            let path = self.file_path.parse()?;
            let kind = match self.event_type.as_str() {
                "file_created" => RemoteChangeKind::Created,
                "file_updated" => RemoteChangeKind::Updated,
                "file_deleted" => RemoteChangeKind::Deleted,
                "file_renamed" => RemoteChangeKind::Renamed {
                    from: self
                        .old_path
                        .as_deref()
                        .or(self.metadata.old_path.as_deref())
                        .map(str::parse)
                        .transpose()?,
                },
                _ => RemoteChangeKind::Unknown,
            };
            Ok((path, kind))
        };
        match checked() {
            Ok((path, kind)) => Ok(RemoteChange {
                id: self.id,
                kind,
                path,
                version: self.version,
                actor_id: self.actor_id,
                device_id: self.device_id,
                created_at: self.created_at,
            }),
            Err(reason) => Err(Rejected {
                key: self.file_path,
                reason,
            }),
        }
    }
}

/// One page of a vault's change feed.
#[derive(Debug)]
pub struct ChangePage {
    pub changes: Listing<RemoteChange>,
    /// The latest event of the page, which may belong to a rejected change.
    pub last_event: Option<EventId>,
}

impl ChangePage {
    pub fn len(&self) -> usize {
        self.changes.items.len() + self.changes.rejected.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub fn parse_changes(json: &[u8]) -> Result<ChangePage, WireError> {
    let changes: Vec<RawChange> = serde_json::from_slice(json)?;
    Ok(ChangePage {
        last_event: changes.iter().filter_map(|change| change.id).max(),
        changes: Listing::collect(changes.into_iter().map(RawChange::parse)),
    })
}

/// Parses one server-sent event, whose name and id replace the ones in the payload. Returns `None`
/// for events about the vault instead of a file.
pub fn parse_event(
    name: &str,
    id: Option<EventId>,
    data: &[u8],
) -> Result<Option<RemoteChange>, WireError> {
    let payload: serde_json::Value = serde_json::from_slice(data)?;
    if !payload["file_path"].is_string() {
        return Ok(None);
    }
    let change = RawChange {
        id,
        event_type: name.to_owned(),
        ..serde_json::from_value(payload)?
    };
    change.parse().map(Some).map_err(|rejected| rejected.reason)
}
