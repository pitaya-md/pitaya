//! The ordered store under a plugin's `indexedDB`. The guest builds databases, indexes and cursors
//! out of byte keys. One thread owns the file, so a plugin never waits for the disk.

use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use redb::{
    Builder, Database as Store, DatabaseError, Durability, ReadTransaction, ReadableDatabase,
    ReadableTable, TableDefinition, WriteTransaction, backends::InMemoryBackend,
};
use rustc_hash::FxHashMap;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    host::{HostError, HostResult},
    reply::{Payload, Reply},
};

const ENTRIES: TableDefinition<'_, &[u8], &[u8]> = TableDefinition::new("entries");
const CACHE_SIZE: usize = 4 * 1024 * 1024;
/// A commit is on the disk after this long. Until then a crash can lose it, but not damage the rest.
const WRITE_DELAY: Duration = Duration::from_millis(200);
/// A plugin that restarts may open its file before the last run has closed it.
const OPEN_PATIENCE: Duration = Duration::from_secs(5);
const OPEN_POLL: Duration = Duration::from_millis(10);

/// Where a plugin's databases live.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DatabaseLocation {
    /// A file of this plugin alone, outside what the vault syncs. The application deletes it with
    /// the plugin. Its folder exists.
    File(PathBuf),
    /// Gone with the plugin's runtime.
    Memory,
}

/// One step of a transaction. Keys and values come one after another in the body of the request,
/// and the numbers are their lengths. A range includes its first key and leaves out its last.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(tag = "op", rename_all = "kebab-case")]
pub(crate) enum Operation {
    Get {
        key: usize,
    },
    Put {
        key: usize,
        value: usize,
    },
    Delete {
        key: usize,
    },
    DeleteRange {
        from: usize,
        to: usize,
    },
    Count {
        from: usize,
        to: usize,
    },
    Scan {
        from: usize,
        to: usize,
        reverse: bool,
        limit: usize,
        values: bool,
    },
}

/// A transaction of one runtime.
type TransactionId = (u32, u32);

enum Command {
    Begin {
        id: TransactionId,
        write: bool,
        reply: Reply<()>,
    },
    Run {
        id: TransactionId,
        operations: Vec<Operation>,
        body: Vec<u8>,
        reply: Reply<Payload>,
    },
    Finish {
        id: TransactionId,
        commit: bool,
        reply: Reply<()>,
    },
    Disconnect {
        client: u32,
    },
}

/// The databases of one plugin, shared by its runtimes.
pub(crate) struct Database {
    commands: Mutex<Option<Sender<Command>>>,
    thread: Option<JoinHandle<()>>,
    next_client: AtomicU32,
}

impl Database {
    pub(crate) fn open(location: DatabaseLocation) -> HostResult<Self> {
        let (commands, receiver) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("plugin-database".to_owned())
            .spawn(move || serve(&location, &receiver))
            .map_err(|error| HostError::Failed(error.to_string()))?;
        Ok(Self {
            commands: Mutex::new(Some(commands)),
            thread: Some(thread),
            next_client: AtomicU32::new(0),
        })
    }

    fn send(&self, command: Command) {
        // Dropping the command answers its request with a failure.
        if let Some(commands) = &*self.commands() {
            let _ = commands.send(command);
        }
    }

    fn commands(&self) -> MutexGuard<'_, Option<Sender<Command>>> {
        self.commands.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets go of the file after what was sent before, without waiting for it.
    pub(crate) fn close(&self) {
        *self.commands() = None;
    }
}

impl Drop for Database {
    fn drop(&mut self) {
        self.close();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("a plugin's database thread panicked");
        }
    }
}

/// One runtime's use of the databases. Its open transactions end with it.
pub(crate) struct DatabaseClient {
    database: Arc<Database>,
    id: u32,
}

impl DatabaseClient {
    pub(crate) fn new(database: Arc<Database>) -> Self {
        let id = database.next_client.fetch_add(1, Ordering::Relaxed);
        Self { database, id }
    }

    pub(crate) fn begin(&self, transaction: u32, write: bool, reply: Reply<()>) {
        let id = (self.id, transaction);
        self.database.send(Command::Begin { id, write, reply });
    }

    pub(crate) fn run(
        &self,
        transaction: u32,
        operations: Vec<Operation>,
        body: Vec<u8>,
        reply: Reply<Payload>,
    ) {
        self.database.send(Command::Run {
            id: (self.id, transaction),
            operations,
            body,
            reply,
        });
    }

    pub(crate) fn finish(&self, transaction: u32, commit: bool, reply: Reply<()>) {
        let id = (self.id, transaction);
        self.database.send(Command::Finish { id, commit, reply });
    }
}

impl Drop for DatabaseClient {
    fn drop(&mut self) {
        self.database.send(Command::Disconnect { client: self.id });
    }
}

fn failed(error: impl Into<redb::Error>) -> HostError {
    HostError::Failed(format!("the database failed: {}", error.into()))
}

fn serve(location: &DatabaseLocation, commands: &Receiver<Command>) {
    let store = match open(location) {
        Ok(store) => store,
        Err(error) => {
            log::error!("a plugin's databases did not open: {error}");
            for command in commands {
                refuse(command, &error);
            }
            return;
        }
    };
    let mut transactions = Transactions {
        store: &store,
        open: FxHashMap::default(),
        writer: None,
        waiting: VecDeque::new(),
        unwritten_since: None,
    };
    loop {
        let received = match transactions.unwritten_since {
            Some(since) if transactions.writer.is_none() => commands
                .recv_timeout((since + WRITE_DELAY).saturating_duration_since(Instant::now())),
            _ => commands.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match received {
            Ok(command) => transactions.receive(command),
            Err(RecvTimeoutError::Timeout) => transactions.write_out(),
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    transactions.open.clear();
    transactions.write_out();
}

fn refuse(command: Command, error: &HostError) {
    match command {
        Command::Begin { reply, .. } | Command::Finish { reply, .. } => {
            reply.send(Err(error.clone()));
        }
        Command::Run { reply, .. } => reply.send(Err(error.clone())),
        Command::Disconnect { .. } => {}
    }
}

fn open(location: &DatabaseLocation) -> HostResult<Store> {
    let store = match location {
        DatabaseLocation::Memory => Builder::new()
            .set_cache_size(CACHE_SIZE)
            .create_with_backend(InMemoryBackend::new())
            .map_err(failed)?,
        DatabaseLocation::File(path) => open_file(path)?,
    };
    let transaction = store.begin_write().map_err(failed)?;
    transaction.open_table(ENTRIES).map_err(failed)?;
    transaction.commit().map_err(failed)?;
    Ok(store)
}

fn open_file(path: &Path) -> HostResult<Store> {
    let deadline = Instant::now() + OPEN_PATIENCE;
    loop {
        match Builder::new().set_cache_size(CACHE_SIZE).create(path) {
            Err(DatabaseError::DatabaseAlreadyOpen) if Instant::now() < deadline => {
                thread::sleep(OPEN_POLL);
            }
            result => return result.map_err(failed),
        }
    }
}

enum Transaction {
    Read(ReadTransaction),
    Write(Box<WriteTransaction>),
}

/// Transactions start in the order in which they were asked for. Only one writes at a time, and
/// everything that comes after it waits, so that a transaction sees all that was committed before.
struct Transactions<'store> {
    store: &'store Store,
    open: FxHashMap<TransactionId, Transaction>,
    writer: Option<TransactionId>,
    waiting: VecDeque<(TransactionId, bool, Reply<()>)>,
    unwritten_since: Option<Instant>,
}

impl Transactions<'_> {
    fn receive(&mut self, command: Command) {
        match command {
            Command::Begin { id, write, reply } => self.waiting.push_back((id, write, reply)),
            Command::Run {
                id,
                operations,
                body,
                reply,
            } => return reply.send(self.run(id, &operations, &body)),
            Command::Finish { id, commit, reply } => reply.send(self.finish(id, commit)),
            Command::Disconnect { client } => {
                self.waiting.retain(|((owner, _), ..)| *owner != client);
                self.open.retain(|(owner, _), _| *owner != client);
                self.writer = self.writer.filter(|(owner, _)| *owner != client);
            }
        }
        while self.writer.is_none()
            && let Some((id, write, reply)) = self.waiting.pop_front()
        {
            reply.send(self.begin(id, write));
        }
    }

    fn begin(&mut self, id: TransactionId, write: bool) -> HostResult<()> {
        let transaction = if write {
            Transaction::Write(Box::new(self.store.begin_write().map_err(failed)?))
        } else {
            Transaction::Read(self.store.begin_read().map_err(failed)?)
        };
        if write {
            self.writer = Some(id);
        }
        self.open.insert(id, transaction);
        Ok(())
    }

    fn run(&self, id: TransactionId, operations: &[Operation], body: &[u8]) -> HostResult<Payload> {
        let mut steps = Steps {
            body,
            results: Vec::with_capacity(operations.len()),
            contents: Vec::new(),
        };
        match self.open.get(&id) {
            None => return Err(HostError::Invalid("the transaction is over".to_owned())),
            Some(Transaction::Read(transaction)) => {
                let table = transaction.open_table(ENTRIES).map_err(failed)?;
                for &operation in operations {
                    steps.read(&table, operation)?;
                }
            }
            Some(Transaction::Write(transaction)) => {
                let mut table = transaction.open_table(ENTRIES).map_err(failed)?;
                for &operation in operations {
                    steps.write(&mut table, operation)?;
                }
            }
        }
        Ok((Value::Array(steps.results), Some(steps.contents)))
    }

    fn finish(&mut self, id: TransactionId, commit: bool) -> HostResult<()> {
        if self.writer == Some(id) {
            self.writer = None;
        }
        let Some(transaction) = self.open.remove(&id) else {
            return Err(HostError::Invalid("the transaction is over".to_owned()));
        };
        match transaction {
            Transaction::Write(transaction) if commit => self.commit(*transaction),
            Transaction::Write(transaction) => transaction.abort().map_err(failed),
            Transaction::Read(_) => Ok(()),
        }
    }

    fn commit(&mut self, mut transaction: WriteTransaction) -> HostResult<()> {
        let is_due = self
            .unwritten_since
            .is_some_and(|since| since.elapsed() >= WRITE_DELAY);
        if !is_due {
            transaction
                .set_durability(Durability::None)
                .map_err(failed)?;
        }
        transaction.commit().map_err(failed)?;
        self.unwritten_since = if is_due {
            None
        } else {
            self.unwritten_since.or_else(|| Some(Instant::now()))
        };
        Ok(())
    }

    /// Puts what was committed on the disk.
    fn write_out(&mut self) {
        if self.unwritten_since.take().is_none() {
            return;
        }
        let written = self
            .store
            .begin_write()
            .map_err(failed)
            .and_then(|transaction| transaction.commit().map_err(failed));
        if let Err(error) = written {
            log::error!("a plugin's databases were not saved: {error}");
        }
    }
}

struct Steps<'a> {
    body: &'a [u8],
    results: Vec<Value>,
    contents: Vec<u8>,
}

impl<'a> Steps<'a> {
    fn take(&mut self, length: usize) -> HostResult<&'a [u8]> {
        let (taken, rest) = self
            .body
            .split_at_checked(length)
            .ok_or_else(|| HostError::Invalid("the body is too short".to_owned()))?;
        self.body = rest;
        Ok(taken)
    }

    fn write(
        &mut self,
        table: &mut redb::Table<'_, &'static [u8], &'static [u8]>,
        operation: Operation,
    ) -> HostResult<()> {
        match operation {
            Operation::Put { key, value } => {
                let (key, value) = (self.take(key)?, self.take(value)?);
                table.insert(key, value).map_err(failed)?;
            }
            Operation::Delete { key } => {
                table.remove(self.take(key)?).map_err(failed)?;
            }
            Operation::DeleteRange { from, to } => {
                let (from, to) = (self.take(from)?, self.take(to)?);
                if from < to {
                    table.retain_in(from..to, |_, _| false).map_err(failed)?;
                }
            }
            operation => return self.read(table, operation),
        }
        self.results.push(Value::Null);
        Ok(())
    }

    fn read(
        &mut self,
        table: &impl ReadableTable<&'static [u8], &'static [u8]>,
        operation: Operation,
    ) -> HostResult<()> {
        let result = match operation {
            Operation::Get { key } => {
                let value = table.get(self.take(key)?).map_err(failed)?;
                value.map_or(Value::Null, |value| json!(self.add(value.value())))
            }
            Operation::Count { from, to } => {
                let (from, to) = (self.take(from)?, self.take(to)?);
                let mut count = 0_u64;
                if from < to {
                    for entry in table.range(from..to).map_err(failed)? {
                        entry.map_err(failed)?;
                        count += 1;
                    }
                }
                json!(count)
            }
            Operation::Scan {
                from,
                to,
                reverse,
                limit,
                values,
            } => {
                let (from, to) = (self.take(from)?, self.take(to)?);
                let mut found = Vec::new();
                if from < to {
                    let mut range = table.range(from..to).map_err(failed)?;
                    while found.len() < limit
                        && let Some(entry) = if reverse {
                            range.next_back()
                        } else {
                            range.next()
                        }
                    {
                        let (key, value) = entry.map_err(failed)?;
                        let key = self.add(key.value());
                        let value = if values { self.add(value.value()) } else { 0 };
                        found.push(json!([key, value]));
                    }
                }
                Value::Array(found)
            }
            Operation::Put { .. } | Operation::Delete { .. } | Operation::DeleteRange { .. } => {
                return Err(HostError::Invalid("the transaction only reads".to_owned()));
            }
        };
        self.results.push(result);
        Ok(())
    }

    fn add(&mut self, bytes: &[u8]) -> usize {
        self.contents.extend_from_slice(bytes);
        bytes.len()
    }
}
