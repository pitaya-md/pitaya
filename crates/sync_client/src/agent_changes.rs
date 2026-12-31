//! What an agent changed on the server, so that the app can take it back.

use jiff::Timestamp;
use serde::Deserialize;
use sync::{SyncPath, VaultId};

use crate::{
    Client, Error, Method, Result,
    client::{Call, parse_json, with_query},
};

const NOTES_IN_A_PAGE: usize = 500;

/// A note that an agent wrote, moved or deleted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentChangedNote {
    pub path: SyncPath,
    pub version: u64,
    pub is_deleted: bool,
    pub is_deleted_by_agent: bool,
    /// Where the note was before the agent moved it. Nothing also when a person moved it later, or
    /// when the person who asks may not read that place.
    pub moved_from: Option<SyncPath>,
    pub changed_at: Option<Timestamp>,
    /// The newest first.
    pub runs: Vec<AgentRun>,
}

/// Versions that the agent wrote one after the other, with nobody else between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AgentRun {
    pub start: RunStart,
    pub last_version: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunStart {
    /// The agent created the note.
    Created,
    /// The version right before the run.
    After(u64),
    /// A version beside the run is missing, so nobody can tell whose changes the run holds.
    Unknown,
}

#[derive(Deserialize)]
struct PageBody {
    changes: Vec<ChangeBody>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
struct ChangeBody {
    path: String,
    version: u64,
    deleted: bool,
    deleted_by_agent: bool,
    moved_from: Option<String>,
    changed_at: Option<String>,
    runs: Vec<RunBody>,
}

#[derive(Deserialize)]
struct RunBody {
    start: String,
    before_version: Option<u64>,
    last_version: u64,
}

impl Client {
    /// Also for an access that has ended. A server that cannot tell answers [`Error::NotFound`].
    pub fn agent_changes(&self, vault: &VaultId, id: &str) -> Result<Vec<AgentChangedNote>> {
        let mut notes = Vec::new();
        let mut cursor = None;
        loop {
            let path = with_query(
                &format!("/vaults/v1/{}/agents/{id}/changes", vault.as_str()),
                [
                    ("limit", Some(NOTES_IN_A_PAGE.to_string())),
                    ("cursor", cursor.clone()),
                ],
            );
            let page: PageBody = parse_json(&self.read(Call::new(Method::Get, path))?)?;
            for change in page.changes {
                notes.push(change.try_into()?);
            }
            if page.next_cursor.is_none() || page.next_cursor == cursor {
                return Ok(notes);
            }
            cursor = page.next_cursor;
        }
    }
}

impl TryFrom<ChangeBody> for AgentChangedNote {
    type Error = Error;

    fn try_from(body: ChangeBody) -> Result<Self> {
        let path = |path: String| {
            path.parse::<SyncPath>()
                .map_err(|error| Error::Unexpected(error.into()))
        };
        Ok(Self {
            path: path(body.path)?,
            version: body.version,
            is_deleted: body.deleted,
            is_deleted_by_agent: body.deleted_by_agent,
            moved_from: body.moved_from.map(path).transpose()?,
            changed_at: body.changed_at.and_then(|time| time.parse().ok()),
            runs: body.runs.into_iter().map(Into::into).collect(),
        })
    }
}

impl From<RunBody> for AgentRun {
    fn from(body: RunBody) -> Self {
        let start = match (body.start.as_str(), body.before_version) {
            ("created", _) => RunStart::Created,
            ("changed", Some(version)) => RunStart::After(version),
            _ => RunStart::Unknown,
        };
        Self {
            start,
            last_version: body.last_version,
        }
    }
}
