//! What the engine knows between two starts: `.pitaya/sync.db`. A database that is lost costs time
//! and unneeded conflicts, but no text. It is the only place that knows which texts here came from
//! restricted ones.

use std::{
    fs, io,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{
    Connection, ErrorCode, OpenFlags, OptionalExtension, Row, Transaction, params, types::Type,
};
use rustc_hash::FxHashSet;
use sync::{ContentHash, EventId, PathMap, PathRule, SyncPath, UserId};

use vault::{Vault, WeakVault};

use crate::{
    Activity, ActivityKind, ChangedKey, Error, error::Result, keys::MemberKey,
    trades::origin_of_way,
};

const DATABASE: &str = ".pitaya/sync.db";
const BUSY: Duration = Duration::from_secs(5);
const VERSION: i64 = 5;
/// The last version of the TypeScript engine.
const TYPESCRIPT_VERSION: i64 = 4;
/// The public keys of other members that this device has seen. Whoever shares the key of a vault
/// needs them, so they outlive the rest of the old state.
const MEMBER_KEYS: &str = "memberKeyPins";
/// Problems are counted apart, so that the lines of a large upload do not push them out.
const LOG_LENGTH: i64 = 2000;

const SCHEMA: &str = "
    CREATE TABLE file (
        path TEXT PRIMARY KEY,
        version INTEGER,
        ancestor TEXT,
        sent TEXT,
        conflict TEXT,
        moved_from TEXT,
        is_doubtful INTEGER NOT NULL DEFAULT 0,
        seen_hash TEXT,
        seen_modified INTEGER,
        seen_size INTEGER
    ) WITHOUT ROWID;
    CREATE TABLE todo (
        path TEXT PRIMARY KEY,
        asks_server INTEGER NOT NULL,
        attempts INTEGER NOT NULL,
        first INTEGER NOT NULL,
        due INTEGER NOT NULL,
        reason TEXT
    ) WITHOUT ROWID;
    CREATE TABLE held (server_path TEXT PRIMARY KEY, path TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE write (
        path TEXT PRIMARY KEY,
        content TEXT NOT NULL,
        version INTEGER,
        ancestor TEXT,
        conflict TEXT
    ) WITHOUT ROWID;
    CREATE TABLE rename (path TEXT PRIMARY KEY, moved_from TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE fact (name TEXT PRIMARY KEY, value TEXT NOT NULL) WITHOUT ROWID;
    CREATE TABLE log (
        id INTEGER PRIMARY KEY,
        at INTEGER NOT NULL,
        kind TEXT NOT NULL,
        path TEXT NOT NULL,
        detail TEXT NOT NULL
    );
";

/// Starts the name of the fact about a file that the person can no longer open.
const LOST: &str = "lost ";
const RULE: &str = "rule ";
const DETOUR: &str = "detour ";
const HOLD: &str = "hold ";
/// Starts the name of the fact about a rename by another device that is not repeated here yet.
const RENAMED: &str = "renamed ";
const ORIGIN: &str = "origin ";
/// Starts the name of the fact about the text that a file had when this device lost the others who
/// shared it, or left them.
const SHARED: &str = "shared ";

/// What there is to remember about a file that is gone here, until the server knows.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Mark {
    /// The server has to forget its versions once it is deleted there.
    Erase,
    /// It does not count as moved: somebody deleted it in the app, or its versions have to stay
    /// where they are.
    Deleted,
    /// It had a restriction of its own and was deleted on the server.
    Unrestricted,
    /// Others wrote in it live, so it can end in the middle of a word of theirs.
    Live,
    /// Its text gave way to the one that others share live. What it alone had is in the version of
    /// the server that the mark tells, and they may not have merged it yet.
    Adopted,
    /// The server went back, and has something else than what this device knows of it.
    Rewound,
}

impl Mark {
    fn fact(self, path: &SyncPath) -> String {
        match self {
            Self::Erase => format!("erase {path}"),
            Self::Deleted => format!("deleted {path}"),
            Self::Unrestricted => format!("unrestricted {path}"),
            Self::Live => format!("live {path}"),
            Self::Adopted => format!("adopted {path}"),
            Self::Rewound => format!("rewound {path}"),
        }
    }
}

/// What this device and the server last agreed on for one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FileRecord {
    pub version: Option<u64>,
    /// The content of that version. A merge starts from it.
    pub ancestor: Option<ContentHash>,
    /// Content on its way to the server. It may have arrived without an answer.
    pub sent: Option<ContentHash>,
    /// The content with both versions in it, while a person has to decide.
    pub conflict: Option<ContentHash>,
    /// The path on the server, while a rename from here has not arrived there.
    pub moved_from: Option<SyncPath>,
    /// Still good as an ancestor, but a missing file says nothing about a deletion.
    pub is_doubtful: bool,
    pub seen: Option<Seen>,
}

impl FileRecord {
    /// Whether `ancestor` is what the server had the last time.
    pub fn is_certain(&self) -> bool {
        !self.is_doubtful && self.sent.is_none()
    }
}

/// Saves reading a file that did not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Seen {
    pub hash: ContentHash,
    pub modified: i64,
    pub size: u64,
}

/// A file that has to be compared with the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Todo {
    /// Whether the server may have something new.
    pub asks_server: bool,
    pub attempts: u32,
    pub first: SystemTime,
    pub due: SystemTime,
    /// Why the last attempt did not work, for a person to read.
    pub reason: Option<String>,
}

/// A write to the vault that may or may not have happened.
#[derive(Clone, Debug)]
pub(crate) struct PlannedWrite {
    pub content: ContentHash,
    pub record: FileRecord,
}

pub(crate) struct Store {
    /// Another engine may write once the vault is closed, so this one stops then.
    vault: WeakVault,
    connection: Connection,
    files: PathMap<FileRecord>,
    /// From the path on the server to the one here, for renames that have not arrived there.
    leaving: PathMap<SyncPath>,
    todos: PathMap<Todo>,
    held: PathMap<SyncPath>,
    /// The files that the person lost the access to, with their last content.
    lost: PathMap<Option<ContentHash>>,
    rules: PathMap<PathRule>,
    /// The places on the way of files that trade paths, until the server has them there.
    detours: PathMap<Detour>,
    /// The places where trades wait, with the rule that held there when that began.
    holds: PathMap<String>,
    renames: PathMap<SyncPath>,
    origins: PathMap<Origin>,
    shared: PathMap<ContentHash>,
    /// The texts in `start`, encrypted: what files had before their changes that were not sent.
    starts: FxHashSet<ContentHash>,
}

/// How a file frees its path on the server for another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Detour {
    pub from: SyncPath,
    /// The rule that goes along to the new path.
    pub rule: Option<PathRule>,
}

/// The restricted file that a text here comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    /// The path of the rule that restricted it.
    pub rule: String,
    pub from: SyncPath,
    /// The text that waits here.
    pub waiting: Option<ContentHash>,
}

impl Store {
    pub fn exists(vault: &Vault) -> bool {
        vault.location().join(DATABASE).exists()
    }

    pub fn open(vault: &Vault) -> Result<Self> {
        let location = &vault.location().join(DATABASE);
        match Self::try_open(vault, location) {
            Err(error) if is_damaged(&error) => {
                log::warn!("starting with a new sync state: {error}");
                remove(location).map_err(|error| Error::InvalidState(error.to_string()))?;
                Self::try_open(vault, location)
            }
            opened => opened,
        }
    }

    fn try_open(vault: &Vault, location: &Path) -> Result<Self> {
        let mut connection = Connection::open(location)?;
        connection.busy_timeout(BUSY)?;
        connection.pragma_update(None, "journal_mode", "WAL")?;
        connection.pragma_update(None, "synchronous", "NORMAL")?;
        let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            VERSION => {}
            0 | TYPESCRIPT_VERSION => create(&mut connection)?,
            newer if newer > VERSION => return Err(Error::NewerState),
            unknown => return Err(Error::InvalidState(format!("version {unknown}"))),
        }
        connection.execute_batch(&format!(
            "CREATE TABLE IF NOT EXISTS {MEMBER_KEYS} (
                userId TEXT PRIMARY KEY,
                fingerprint TEXT NOT NULL,
                pendingFingerprint TEXT
            );
            CREATE TABLE IF NOT EXISTS start (content TEXT PRIMARY KEY, sealed BLOB NOT NULL);
            DELETE FROM start WHERE content NOT IN
                (SELECT ancestor FROM file WHERE ancestor IS NOT NULL)
                AND content NOT IN (SELECT value FROM fact WHERE name LIKE '{SHARED}%');"
        ))?;
        let files = load(
            &connection,
            "SELECT path, version, ancestor, sent, conflict, moved_from, is_doubtful, seen_hash,
                seen_modified, seen_size FROM file",
            read_file,
        )?;
        let todos = load(
            &connection,
            "SELECT path, asks_server, attempts, first, due, reason FROM todo",
            |row| {
                Ok(Todo {
                    asks_server: row.get(1)?,
                    attempts: row.get(2)?,
                    first: time(row.get(3)?),
                    due: time(row.get(4)?),
                    reason: row.get(5)?,
                })
            },
        )?;
        let held = load(&connection, "SELECT server_path, path FROM held", |row| {
            parsed(row, 1)
        })?;
        let lost = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(lost_file).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let rules = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(note_rule).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let detours = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(detour).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let holds = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(hold).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let renames = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(renamed).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let shared = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(shared_text).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let origins = connection
            .prepare("SELECT name, value FROM fact")?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|fact| fact.map(origin).transpose())
            .collect::<rusqlite::Result<_>>()?;
        let starts = connection
            .prepare("SELECT content FROM start")?
            .query_map([], |row| parsed(row, 0))?
            .collect::<rusqlite::Result<_>>()?;
        let leaving = files
            .iter()
            .filter_map(|(path, record)| Some((record.moved_from.clone()?, path.clone())))
            .collect();
        Ok(Self {
            vault: vault.downgrade(),
            connection,
            files,
            leaving,
            todos,
            held,
            lost,
            rules,
            detours,
            holds,
            renames,
            origins,
            shared,
            starts,
        })
    }

    pub fn files(&self) -> &PathMap<FileRecord> {
        &self.files
    }

    pub fn file(&self, path: &SyncPath) -> Option<&FileRecord> {
        self.files.get(path)
    }

    pub fn set_file(&mut self, path: &SyncPath, record: FileRecord) -> Result<()> {
        let _open = self.vault.upgrade()?;
        if self.files.get(path) == Some(&record) {
            return Ok(());
        }
        write_file(&self.connection, path, &record)?;
        self.remember(path.clone(), Some(record));
        Ok(())
    }

    pub fn update_file(
        &mut self,
        path: &SyncPath,
        update: impl FnOnce(&mut FileRecord),
    ) -> Result<()> {
        let mut record = self.files.get(path).cloned().unwrap_or_default();
        update(&mut record);
        self.set_file(path, record)
    }

    pub fn remove_file(&mut self, path: &SyncPath) -> Result<Option<FileRecord>> {
        let _open = self.vault.upgrade()?;
        if !self.files.contains_key(path) {
            return Ok(None);
        }
        self.connection
            .prepare_cached("DELETE FROM file WHERE path = ?1")?
            .execute([path.as_str()])?;
        let removed = self.files.get(path).cloned();
        self.remember(path.clone(), None);
        Ok(removed)
    }

    /// Replaces the records of several paths in one step. `None` removes one.
    pub fn exchange_files(&mut self, changes: Vec<(SyncPath, Option<FileRecord>)>) -> Result<()> {
        let _open = self.vault.upgrade()?;
        let transaction = self.connection.transaction()?;
        for (path, record) in &changes {
            match record {
                Some(record) => write_file(&transaction, path, record)?,
                None => {
                    transaction
                        .prepare_cached("DELETE FROM file WHERE path = ?1")?
                        .execute([path.as_str()])?;
                }
            }
        }
        transaction.commit()?;
        for (path, record) in changes {
            self.remember(path, record);
        }
        Ok(())
    }

    fn remember(&mut self, path: SyncPath, record: Option<FileRecord>) {
        let is_leaving = record.as_ref().and_then(|record| record.moved_from.clone());
        let known = match record {
            Some(record) => self.files.insert(path.clone(), record),
            None => self.files.swap_remove(&path),
        };
        if let Some(from) = known.and_then(|known| known.moved_from)
            && self.leaving.get(&from) == Some(&path)
        {
            self.leaving.swap_remove(&from);
        }
        if let Some(from) = is_leaving {
            self.leaving.insert(from, path);
        }
    }

    pub fn starts(&self) -> &FxHashSet<ContentHash> {
        &self.starts
    }

    pub fn has_start(&self, content: ContentHash) -> bool {
        self.starts.contains(&content)
    }

    pub fn keep_start(&mut self, content: ContentHash, sealed: &[u8]) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("INSERT OR REPLACE INTO start (content, sealed) VALUES (?1, ?2)")?
            .execute(params![content.to_string(), sealed])?;
        self.starts.insert(content);
        Ok(())
    }

    pub fn start(&self, content: ContentHash) -> Option<Vec<u8>> {
        if !self.starts.contains(&content) {
            return None;
        }
        let read = self
            .connection
            .prepare_cached("SELECT sealed FROM start WHERE content = ?1")
            .and_then(|mut query| query.query_row([content.to_string()], |row| row.get(0)));
        read.inspect_err(|error| log::warn!("a merge does without the text kept here: {error}"))
            .ok()
    }

    pub fn forget_start(&mut self, content: ContentHash) -> Result<()> {
        if !self.starts.contains(&content) {
            return Ok(());
        }
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM start WHERE content = ?1")?
            .execute([content.to_string()])?;
        self.starts.remove(&content);
        Ok(())
    }

    /// The file that still has this path on the server, because its rename has not arrived there.
    pub fn leaving(&self, path: &SyncPath) -> Option<&SyncPath> {
        self.leaving.get(path)
    }

    /// The new paths of the files whose renames have not arrived on the server.
    pub fn unsent_renames(&self) -> impl Iterator<Item = &SyncPath> {
        self.leaving.values()
    }

    /// Keeps the records as ancestors only.
    pub fn doubt_files(&mut self, is_doubtful: impl Fn(&SyncPath) -> bool) -> Result<()> {
        let _open = self.vault.upgrade()?;
        let changes = self
            .files
            .iter()
            .filter(|(path, record)| !record.is_doubtful && is_doubtful(path))
            .map(|(path, record)| {
                let record = FileRecord {
                    is_doubtful: true,
                    ..record.clone()
                };
                (path.clone(), Some(record))
            })
            .collect();
        self.exchange_files(changes)
    }

    pub fn todos(&self) -> &PathMap<Todo> {
        &self.todos
    }

    pub fn set_todo(&mut self, path: &SyncPath, todo: Todo) -> Result<()> {
        let _open = self.vault.upgrade()?;
        write_todo(&self.connection, path, &todo)?;
        self.todos.insert(path.clone(), todo);
        Ok(())
    }

    pub fn finish_todo(&mut self, path: &SyncPath) -> Result<()> {
        let _open = self.vault.upgrade()?;
        if self.todos.swap_remove(path).is_some() {
            self.connection
                .prepare_cached("DELETE FROM todo WHERE path = ?1")?
                .execute([path.as_str()])?;
        }
        Ok(())
    }

    /// Adds what the server reported and moves the cursor past it, in one step. Nothing else tells
    /// later that a file here is one with another name there.
    pub fn take_changes(
        &mut self,
        todos: Vec<(SyncPath, Todo)>,
        renames: PathMap<SyncPath>,
        facts: &[(&str, String)],
    ) -> Result<()> {
        let _open = self.vault.upgrade()?;
        let transaction = self.connection.transaction()?;
        for (path, todo) in &todos {
            write_todo(&transaction, path, todo)?;
        }
        for path in self
            .renames
            .keys()
            .filter(|path| !renames.contains_key(*path))
        {
            forget_fact(&transaction, &format!("{RENAMED}{path}"))?;
        }
        for (path, from) in &renames {
            if self.renames.get(path) != Some(from) {
                write_fact(&transaction, &format!("{RENAMED}{path}"), from.as_str())?;
            }
        }
        for (name, value) in facts {
            write_fact(&transaction, name, value)?;
        }
        transaction.commit()?;
        self.todos.extend(todos);
        self.renames = renames;
        Ok(())
    }

    pub fn is_held(&self, path: &SyncPath) -> bool {
        self.held.values().any(|held| held == path)
    }

    pub fn hold(&mut self, server_path: &SyncPath, path: Option<SyncPath>) -> Result<()> {
        let _open = self.vault.upgrade()?;
        match path {
            Some(path) => {
                self.connection.execute(
                    "INSERT OR REPLACE INTO held (server_path, path) VALUES (?1, ?2)",
                    [server_path.as_str(), path.as_str()],
                )?;
                self.held.insert(server_path.clone(), path);
            }
            None => {
                if self.held.swap_remove(server_path).is_some() {
                    self.connection.execute(
                        "DELETE FROM held WHERE server_path = ?1",
                        [server_path.as_str()],
                    )?;
                }
            }
        }
        Ok(())
    }

    pub fn release_all(&mut self) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection.execute("DELETE FROM held", [])?;
        self.held.clear();
        Ok(())
    }

    pub fn plan_write(&mut self, path: &SyncPath, write: &PlannedWrite) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached(
                "INSERT OR REPLACE INTO write (path, content, version, ancestor, conflict)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
            )?
            .execute(params![
                path.as_str(),
                write.content.to_string(),
                write.record.version,
                write.record.ancestor.map(|hash| hash.to_string()),
                write.record.conflict.map(|hash| hash.to_string()),
            ])?;
        Ok(())
    }

    pub fn planned_writes(&self) -> Result<PathMap<PlannedWrite>> {
        load(
            &self.connection,
            "SELECT path, content, version, ancestor, conflict FROM write",
            |row| {
                Ok(PlannedWrite {
                    content: parsed(row, 1)?,
                    record: FileRecord {
                        version: row.get(2)?,
                        ancestor: optional(row, 3)?,
                        conflict: optional(row, 4)?,
                        ..FileRecord::default()
                    },
                })
            },
        )
    }

    pub fn forget_write(&mut self, path: &SyncPath) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM write WHERE path = ?1")?
            .execute([path.as_str()])?;
        Ok(())
    }

    pub fn plan_rename(&mut self, from: &SyncPath, to: &SyncPath) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection.execute(
            "INSERT OR REPLACE INTO rename (path, moved_from) VALUES (?1, ?2)",
            [to.as_str(), from.as_str()],
        )?;
        Ok(())
    }

    /// The new and the old path of each rename in the vault that may have happened.
    pub fn planned_renames(&self) -> Result<PathMap<SyncPath>> {
        load(
            &self.connection,
            "SELECT path, moved_from FROM rename",
            |row| parsed(row, 1),
        )
    }

    pub fn forget_rename(&mut self, to: &SyncPath) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .execute("DELETE FROM rename WHERE path = ?1", [to.as_str()])?;
        Ok(())
    }

    pub fn fact(&self, name: &str) -> Result<Option<String>> {
        Ok(self
            .connection
            .prepare_cached("SELECT value FROM fact WHERE name = ?1")?
            .query_row([name], |row| row.get(0))
            .optional()?)
    }

    pub fn set_fact(&mut self, name: &str, value: &str) -> Result<()> {
        let _open = self.vault.upgrade()?;
        write_fact(&self.connection, name, value)
    }

    pub fn mark(&mut self, path: &SyncPath, mark: Mark) -> Result<()> {
        self.set_fact(&mark.fact(path), "")
    }

    pub fn mark_adopted(&mut self, path: &SyncPath, version: u64) -> Result<()> {
        self.set_fact(&Mark::Adopted.fact(path), &version.to_string())
    }

    /// The version of the server with what the text of the others lacks, until this device has it.
    pub fn adopted(&self, path: &SyncPath) -> Result<Option<u64>> {
        let known = self.file(path).and_then(|record| record.version);
        let version = self.fact(&Mark::Adopted.fact(path))?;
        let version = version.and_then(|version| version.parse().ok());
        Ok(version.filter(|version| known < Some(*version)))
    }

    pub fn has_mark(&self, path: &SyncPath, mark: Mark) -> Result<bool> {
        Ok(self.fact(&mark.fact(path))?.is_some())
    }

    pub fn unmark(&mut self, path: &SyncPath, mark: Mark) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM fact WHERE name = ?1")?
            .execute([mark.fact(path)])?;
        Ok(())
    }

    pub fn lost(&self) -> &PathMap<Option<ContentHash>> {
        &self.lost
    }

    pub fn is_lost(&self, path: &SyncPath) -> bool {
        self.lost.contains_key(path)
    }

    /// Without a content, what is known of it stays.
    pub fn lose(&mut self, path: &SyncPath, content: Option<ContentHash>) -> Result<()> {
        let known = self.lost.get(path);
        let content = content.or(known.copied().flatten());
        if known == Some(&content) {
            return Ok(());
        }
        let value = content.map(|content| content.to_string());
        self.set_fact(&format!("{LOST}{path}"), &value.unwrap_or_default())?;
        self.lost.insert(path.clone(), content);
        Ok(())
    }

    /// The person can open what the server has at this path.
    pub fn regain(&mut self, path: &SyncPath) -> Result<()> {
        if !self.lost.contains_key(path) {
            return Ok(());
        }
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM fact WHERE name = ?1")?
            .execute([format!("{LOST}{path}")])?;
        self.lost.swap_remove(path);
        Ok(())
    }

    /// The restrictions of single files, by their paths.
    pub fn rules(&self) -> &PathMap<PathRule> {
        &self.rules
    }

    pub fn set_rule(&mut self, path: &SyncPath, rule: PathRule) -> Result<()> {
        if self.rules.get(path) == Some(&rule) {
            return Ok(());
        }
        let value =
            serde_json::to_string(&rule).map_err(|error| Error::InvalidState(error.to_string()))?;
        self.set_fact(&format!("{RULE}{path}"), &value)?;
        self.rules.insert(path.clone(), rule);
        Ok(())
    }

    pub fn forget_rule(&mut self, path: &SyncPath) -> Result<()> {
        if !self.rules.contains_key(path) {
            return Ok(());
        }
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM fact WHERE name = ?1")?
            .execute([format!("{RULE}{path}")])?;
        self.rules.swap_remove(path);
        Ok(())
    }

    pub fn detours(&self) -> &PathMap<Detour> {
        &self.detours
    }

    pub fn plan_detour(&mut self, way: &SyncPath, detour: &Detour) -> Result<()> {
        let value = serde_json::to_string(&detour.rule)
            .map_err(|error| Error::InvalidState(error.to_string()))?;
        self.set_fact(&format!("{DETOUR}{way}"), &value)?;
        self.detours.insert(way.clone(), detour.clone());
        Ok(())
    }

    pub fn forget_detour(&mut self, way: &SyncPath) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM fact WHERE name = ?1")?
            .execute([format!("{DETOUR}{way}")])?;
        self.detours.swap_remove(way);
        Ok(())
    }

    pub fn holds(&self) -> &PathMap<String> {
        &self.holds
    }

    pub fn hold_trade(&mut self, path: &SyncPath, rule: &str) -> Result<()> {
        self.set_fact(&format!("{HOLD}{path}"), rule)?;
        self.holds.insert(path.clone(), rule.to_owned());
        Ok(())
    }

    pub fn forget_hold(&mut self, path: &SyncPath) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("DELETE FROM fact WHERE name = ?1")?
            .execute([format!("{HOLD}{path}")])?;
        self.holds.swap_remove(path);
        Ok(())
    }

    /// Renames by other devices that are not repeated here yet, from the new path to the old one.
    pub fn renames(&self) -> &PathMap<SyncPath> {
        &self.renames
    }

    pub fn finish_learned_rename(&mut self, to: &SyncPath) -> Result<Option<SyncPath>> {
        let _open = self.vault.upgrade()?;
        if !self.renames.contains_key(to) {
            return Ok(None);
        }
        forget_fact(&self.connection, &format!("{RENAMED}{to}"))?;
        Ok(self.renames.swap_remove(to))
    }

    /// The text that others had as well when they were last here.
    pub fn shared(&self, path: &SyncPath) -> Option<ContentHash> {
        self.shared.get(path).copied()
    }

    pub fn shared_texts(&self) -> &PathMap<ContentHash> {
        &self.shared
    }

    pub fn set_shared(&mut self, path: &SyncPath, content: ContentHash) -> Result<()> {
        self.set_fact(&format!("{SHARED}{path}"), &content.to_string())?;
        self.shared.insert(path.clone(), content);
        Ok(())
    }

    pub fn forget_shared(&mut self, path: &SyncPath) -> Result<()> {
        if self.shared.contains_key(path) {
            let _open = self.vault.upgrade()?;
            forget_fact(&self.connection, &format!("{SHARED}{path}"))?;
            self.shared.swap_remove(path);
        }
        Ok(())
    }

    pub fn origins(&self) -> &PathMap<Origin> {
        &self.origins
    }

    pub fn set_origin(&mut self, path: &SyncPath, origin: Origin) -> Result<()> {
        let waiting = origin.waiting.map(|content| content.to_string());
        let value = serde_json::to_string(&(
            &origin.rule,
            origin.from.as_str(),
            waiting.unwrap_or_default(),
        ))
        .map_err(|error| Error::InvalidState(error.to_string()))?;
        self.set_fact(&format!("{ORIGIN}{path}"), &value)?;
        self.origins.insert(path.clone(), origin);
        Ok(())
    }

    pub fn forget_origin(&mut self, path: &SyncPath) -> Result<()> {
        if self.origins.contains_key(path) {
            let _open = self.vault.upgrade()?;
            forget_fact(&self.connection, &format!("{ORIGIN}{path}"))?;
            self.origins.swap_remove(path);
        }
        Ok(())
    }

    pub fn forget_starts(&mut self) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection.execute("DELETE FROM start", [])?;
        self.starts.clear();
        Ok(())
    }

    pub fn cursor(&self) -> Result<Option<EventId>> {
        let stored = self.fact("cursor")?;
        Ok(stored.and_then(|text| text.parse().ok()))
    }

    /// Forgets everything about another vault or server. The log stays.
    pub fn start_over(&mut self) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection.execute_batch(
            "BEGIN;
             DELETE FROM file; DELETE FROM todo; DELETE FROM held; DELETE FROM write;
             DELETE FROM rename; DELETE FROM fact; DELETE FROM start;
             COMMIT;",
        )?;
        self.files.clear();
        self.leaving.clear();
        self.todos.clear();
        self.held.clear();
        self.lost.clear();
        self.rules.clear();
        self.detours.clear();
        self.holds.clear();
        self.renames.clear();
        self.origins.clear();
        self.shared.clear();
        self.starts.clear();
        Ok(())
    }

    pub fn member_key(&self, member: &UserId) -> Result<Option<MemberKey>> {
        let query =
            format!("SELECT fingerprint, pendingFingerprint FROM {MEMBER_KEYS} WHERE userId = ?1");
        let read = |row: &Row<'_>| {
            Ok(MemberKey {
                fingerprint: row.get(0)?,
                offered: row.get(1)?,
            })
        };
        let mut statement = self.connection.prepare_cached(&query)?;
        Ok(statement.query_row([member.as_str()], read).optional()?)
    }

    pub fn set_member_key(&mut self, member: &UserId, key: &MemberKey) -> Result<()> {
        let _open = self.vault.upgrade()?;
        let query = format!("INSERT OR REPLACE INTO {MEMBER_KEYS} VALUES (?1, ?2, ?3)");
        self.connection.prepare_cached(&query)?.execute(params![
            member.as_str(),
            key.fingerprint,
            key.offered
        ])?;
        Ok(())
    }

    pub fn changed_member_keys(&self) -> Result<Vec<ChangedKey>> {
        let query = format!(
            "SELECT userId, fingerprint, pendingFingerprint FROM {MEMBER_KEYS}
             WHERE pendingFingerprint IS NOT NULL ORDER BY userId"
        );
        let mut statement = self.connection.prepare_cached(&query)?;
        let rows = statement.query_map([], |row| {
            Ok(ChangedKey {
                member: UserId::new(row.get::<_, String>(0)?),
                known: row.get(1)?,
                offered: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn log(&mut self, activity: &Activity) -> Result<()> {
        let _open = self.vault.upgrade()?;
        self.connection
            .prepare_cached("INSERT INTO log (at, kind, path, detail) VALUES (?1, ?2, ?3, ?4)")?
            .execute(params![
                milliseconds(activity.at),
                activity.kind.name(),
                activity.path,
                activity.detail,
            ])?;
        let is_problem = activity.kind.is_problem();
        let alike: Vec<_> = ActivityKind::ALL
            .iter()
            .filter(|kind| kind.is_problem() == is_problem)
            .map(|kind| format!("'{}'", kind.name()))
            .collect();
        let alike = alike.join(", ");
        let query = format!(
            "DELETE FROM log WHERE kind IN ({alike}) AND id <= (
                SELECT id FROM log WHERE kind IN ({alike}) ORDER BY id DESC LIMIT 1 OFFSET ?1
            )"
        );
        self.connection
            .prepare_cached(&query)?
            .execute([LOG_LENGTH])?;
        Ok(())
    }

    /// The latest entries, newest first.
    pub fn activities(&self, limit: usize) -> Result<Vec<Activity>> {
        activities(&self.connection, limit)
    }
}

/// The whole log of a vault, newest first, whether an engine runs or not. Empty for a vault that
/// never synced with this app.
pub fn read_log(vault: &Vault) -> Result<Vec<Activity>> {
    let location = vault.location().join(DATABASE);
    if !location.exists() {
        return Ok(Vec::new());
    }
    let connection = Connection::open_with_flags(
        location,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    connection.busy_timeout(BUSY)?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |row| row.get(0))?;
    match version {
        VERSION => activities(&connection, usize::MAX),
        newer if newer > VERSION => Err(Error::NewerState),
        _ => Ok(Vec::new()),
    }
}

fn activities(connection: &Connection, limit: usize) -> Result<Vec<Activity>> {
    let mut statement = connection
        .prepare_cached("SELECT at, kind, path, detail FROM log ORDER BY id DESC LIMIT ?1")?;
    let rows = statement.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
        let kind: String = row.get(1)?;
        let (at, path, detail) = (time(row.get(0)?), row.get(2)?, row.get(3)?);
        Ok(ActivityKind::from_name(&kind).map(|kind| Activity {
            at,
            kind,
            path,
            detail,
        }))
    })?;
    Ok(rows
        .filter_map(|activity| activity.transpose())
        .collect::<rusqlite::Result<_>>()?)
}

fn note_rule((name, value): (String, String)) -> Option<(SyncPath, PathRule)> {
    let path = name.strip_prefix(RULE)?.parse().ok()?;
    Some((path, serde_json::from_str(&value).ok()?))
}

fn hold((name, rule): (String, String)) -> Option<(SyncPath, String)> {
    Some((name.strip_prefix(HOLD)?.parse().ok()?, rule))
}

fn detour((name, value): (String, String)) -> Option<(SyncPath, Detour)> {
    let way: SyncPath = name.strip_prefix(DETOUR)?.parse().ok()?;
    let from = origin_of_way(&way)?;
    let rule = serde_json::from_str(&value).ok()?;
    Some((way, Detour { from, rule }))
}

fn renamed((name, value): (String, String)) -> Option<(SyncPath, SyncPath)> {
    Some((
        name.strip_prefix(RENAMED)?.parse().ok()?,
        value.parse().ok()?,
    ))
}

fn origin((name, value): (String, String)) -> Option<(SyncPath, Origin)> {
    let path = name.strip_prefix(ORIGIN)?.parse().ok()?;
    let (rule, from, waiting): (String, String, String) = serde_json::from_str(&value).ok()?;
    let from = from.parse().ok()?;
    let waiting = waiting.parse().ok();
    Some((
        path,
        Origin {
            rule,
            from,
            waiting,
        },
    ))
}

fn shared_text((name, value): (String, String)) -> Option<(SyncPath, ContentHash)> {
    let path = name.strip_prefix(SHARED)?.parse().ok()?;
    Some((path, value.parse().ok()?))
}

fn lost_file((name, value): (String, String)) -> Option<(SyncPath, Option<ContentHash>)> {
    let path = name.strip_prefix(LOST)?.parse().ok()?;
    Some((path, value.parse().ok()))
}

fn create(connection: &mut Connection) -> Result<()> {
    let transaction = connection.transaction()?;
    let old_tables: Vec<String> = transaction
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    transaction.execute_batch(SCHEMA)?;
    if old_tables.iter().any(|name| name == "fileState") {
        take_typescript_files(&transaction)?;
    }
    for table in old_tables {
        if table == MEMBER_KEYS {
            continue;
        }
        transaction.execute_batch(&format!("DROP TABLE \"{}\"", table.replace('"', "\"\"")))?;
    }
    transaction.pragma_update(None, "user_version", VERSION)?;
    transaction.commit()?;
    Ok(())
}

/// The old state does not say which vault it belongs to, so it only helps to merge.
fn take_typescript_files(transaction: &Transaction) -> Result<()> {
    transaction.execute_batch(
        "INSERT INTO file (path, version, ancestor, conflict, is_doubtful)
         SELECT filePath, serverVersion, ancestorHash,
             CASE WHEN syncStatus = 'conflict' THEN localHash END, 1
         FROM fileState",
    )?;
    Ok(())
}

fn write_file(connection: &Connection, path: &SyncPath, record: &FileRecord) -> Result<()> {
    let text = |hash: Option<ContentHash>| hash.map(|hash| hash.to_string());
    connection
        .prepare_cached(
            "INSERT OR REPLACE INTO file (path, version, ancestor, sent, conflict, moved_from,
                is_doubtful, seen_hash, seen_modified, seen_size)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
        )?
        .execute(params![
            path.as_str(),
            record.version,
            text(record.ancestor),
            text(record.sent),
            text(record.conflict),
            record.moved_from.as_ref().map(SyncPath::as_str),
            record.is_doubtful,
            text(record.seen.map(|seen| seen.hash)),
            record.seen.map(|seen| seen.modified),
            record.seen.map(|seen| seen.size),
        ])?;
    Ok(())
}

fn write_todo(connection: &Connection, path: &SyncPath, todo: &Todo) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT OR REPLACE INTO todo (path, asks_server, attempts, first, due, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?
        .execute(params![
            path.as_str(),
            todo.asks_server,
            todo.attempts,
            milliseconds(todo.first),
            milliseconds(todo.due),
            todo.reason,
        ])?;
    Ok(())
}

fn forget_fact(connection: &Connection, name: &str) -> Result<()> {
    connection
        .prepare_cached("DELETE FROM fact WHERE name = ?1")?
        .execute([name])?;
    Ok(())
}

fn write_fact(connection: &Connection, name: &str, value: &str) -> Result<()> {
    connection
        .prepare_cached("INSERT OR REPLACE INTO fact (name, value) VALUES (?1, ?2)")?
        .execute([name, value])?;
    Ok(())
}

/// Reads rows whose first column is a path. A row that does not parse is left out, which only makes
/// the engine compare the file again.
fn load<T>(
    connection: &Connection,
    query: &str,
    read: impl Fn(&Row) -> rusqlite::Result<T>,
) -> Result<PathMap<T>> {
    let mut statement = connection.prepare(query)?;
    let mut rows = statement.query([])?;
    let mut loaded = PathMap::default();
    while let Some(row) = rows.next()? {
        match (parsed(row, 0), read(row)) {
            (Ok(path), Ok(value)) => {
                loaded.insert(path, value);
            }
            (Err(error), _) | (_, Err(error)) => {
                if !matches!(error, rusqlite::Error::FromSqlConversionFailure(..)) {
                    return Err(error.into());
                }
                log::warn!("left out a row of the sync state: {error}");
            }
        }
    }
    Ok(loaded)
}

fn read_file(row: &Row) -> rusqlite::Result<FileRecord> {
    let seen = match (optional(row, 7)?, row.get(8)?, row.get(9)?) {
        (Some(hash), Some(modified), Some(size)) => Some(Seen {
            hash,
            modified,
            size,
        }),
        _ => None,
    };
    Ok(FileRecord {
        version: row.get(1)?,
        ancestor: optional(row, 2)?,
        sent: optional(row, 3)?,
        conflict: optional(row, 4)?,
        moved_from: optional(row, 5)?,
        is_doubtful: row.get(6)?,
        seen,
    })
}

fn optional<T>(row: &Row, column: usize) -> rusqlite::Result<Option<T>>
where
    T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>,
{
    row.get::<_, Option<String>>(column)?
        .map(|text| parse(&text, column))
        .transpose()
}

fn parsed<T>(row: &Row, column: usize) -> rusqlite::Result<T>
where
    T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>,
{
    parse(&row.get::<_, String>(column)?, column)
}

fn parse<T>(text: &str, column: usize) -> rusqlite::Result<T>
where
    T: std::str::FromStr<Err: std::error::Error + Send + Sync + 'static>,
{
    text.parse().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

pub(crate) fn milliseconds(time: SystemTime) -> i64 {
    let elapsed = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
}

pub(crate) fn time(milliseconds: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(milliseconds).unwrap_or_default())
}

fn is_damaged(error: &Error) -> bool {
    match error {
        Error::InvalidState(_) => true,
        Error::State(error) => matches!(
            error.sqlite_error_code(),
            Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
        ),
        _ => false,
    }
}

fn remove(location: &Path) -> io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let mut name = location.as_os_str().to_owned();
        name.push(suffix);
        match fs::remove_file(name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}
