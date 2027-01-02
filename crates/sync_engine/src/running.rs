//! An engine on its own thread.

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use async_channel::{Receiver, Sender};
use parking_lot::Mutex;
use sync_client::{ServerEvent, VaultFiles};
use vault::{Vault, VaultEvent};

use crate::{Engine, ServerHistory, Status};

/// The clock of a computer that sleeps does not tell a waiting thread, so it looks regularly.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
const LISTEN_AGAIN: Duration = Duration::from_secs(2);
const LISTEN_AGAIN_AT_MOST: Duration = Duration::from_secs(60);

enum Message {
    Vault(VaultEvent),
    ServerChanged,
    PeopleChanged,
    Listening(bool),
    Run(Box<dyn FnOnce(&mut Engine) + Send>),
    Stop,
}

/// A vault that syncs until this is dropped.
///
/// Nothing here blocks. Work for the engine waits until the file that is being transferred is done.
pub struct Sync {
    messages: mpsc::Sender<Message>,
    halt: Arc<AtomicBool>,
    /// The engine itself does not keep the vault open.
    _vault: Option<Vault>,
    /// Ends the thread that listens to the server when it is dropped.
    _listening: mpsc::Sender<()>,
    status: Arc<Mutex<Status>>,
    changes: Receiver<()>,
    files: VaultFiles,
    history: ServerHistory,
}

impl Sync {
    pub fn start(mut engine: Engine) -> io::Result<Self> {
        let (messages, inbox) = mpsc::channel();
        let (changed, changes) = async_channel::bounded(1);
        let status = Arc::new(Mutex::new(engine.status()));
        let halt = engine.halt();
        let (stop, stopped) = mpsc::channel();
        let files = engine.files().clone();
        let history = ServerHistory::new(files.clone());
        let vault = engine.release_vault();

        let shown = Arc::clone(&status);
        thread::Builder::new()
            .name("sync".to_owned())
            .spawn(move || {
                work(&mut engine, &inbox, &shown, &changed);
                drop(engine);
                drop(changed);
            })?;
        let doorbell = messages.clone();
        thread::Builder::new()
            .name("sync events".to_owned())
            .spawn({
                let files = files.clone();
                move || listen(&files, &doorbell, &stopped)
            })?;
        Ok(Self {
            messages,
            halt,
            _vault: vault,
            _listening: stop,
            status,
            changes,
            files,
            history,
        })
    }

    pub fn status(&self) -> Status {
        self.status.lock().clone()
    }

    /// Gets a message after the status changed, whatever number of times. It closes when the engine
    /// has ended, which after a drop can take as long as one request. The vault is free before.
    /// Without a drop, the engine ended because it panicked.
    pub fn changes(&self) -> Receiver<()> {
        self.changes.clone()
    }

    /// Its methods block for as long as the server takes.
    pub fn history(&self) -> &ServerHistory {
        &self.history
    }

    /// The vault on the server. Its methods block for as long as the server takes.
    pub fn files(&self) -> &VaultFiles {
        &self.files
    }

    /// Give it every event of the vault, in order.
    pub fn vault_changed(&self, event: VaultEvent) {
        self.send(Message::Vault(event));
    }

    pub fn pause(&self) {
        self.halt.store(true, Ordering::Release);
        drop(self.run(Engine::pause));
    }

    pub fn resume(&self) {
        drop(self.run(Engine::resume));
    }

    pub fn sync_now(&self) {
        drop(self.run(Engine::sync_now));
    }

    /// Runs `work` between two steps of the engine, such as deciding a conflict or reading the log.
    /// The result never arrives when the engine stops first.
    pub fn run<R: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Engine) -> R + Send + 'static,
    ) -> Receiver<R> {
        let (answer, result) = async_channel::bounded(1);
        self.send(Message::Run(Box::new(move |engine| {
            if answer.try_send(work(engine)).is_err() {
                log::trace!("nobody waits for the answer of the sync engine");
            }
        })));
        result
    }

    fn send(&self, message: Message) {
        if self.messages.send(message).is_err() {
            log::error!("the sync engine does not run any more");
        }
    }
}

impl Drop for Sync {
    fn drop(&mut self) {
        self.halt.store(true, Ordering::Release);
        self.send(Message::Stop);
    }
}

fn work(
    engine: &mut Engine,
    inbox: &mpsc::Receiver<Message>,
    shown: &Mutex<Status>,
    changed: &Sender<()>,
) {
    loop {
        let wait = engine.tick().min(LONGEST_WAIT);
        show(engine, shown, changed);
        let mut message = match inbox.recv_timeout(wait) {
            Ok(message) => Some(message),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        while let Some(current) = message {
            match current {
                Message::Vault(event) => engine.vault_changed(&event),
                Message::ServerChanged => engine.server_changed(),
                Message::PeopleChanged => engine.people_changed(),
                Message::Listening(is_listening) => engine.set_listening(is_listening),
                Message::Run(work) => work(engine),
                Message::Stop => return,
            }
            message = inbox.try_recv().ok();
        }
        show(engine, shown, changed);
    }
}

fn show(engine: &Engine, shown: &Mutex<Status>, changed: &Sender<()>) {
    let status = engine.status();
    let mut shown = shown.lock();
    if *shown != status {
        *shown = status;
        if let Err(async_channel::TrySendError::Closed(())) = changed.try_send(()) {
            log::trace!("nobody looks at the status of the sync engine");
        }
    }
}

/// Waits for the server to say that something changed. After the end this can take until the server
/// sends something or the connection times out.
fn listen(files: &VaultFiles, doorbell: &mpsc::Sender<Message>, stopped: &mpsc::Receiver<()>) {
    let mut pause = LISTEN_AGAIN;
    loop {
        match files.events(None) {
            Ok(events) => {
                let mut is_connected = doorbell.send(Message::Listening(true)).is_ok()
                    && doorbell.send(Message::PeopleChanged).is_ok();
                for event in events {
                    match event {
                        Ok(ServerEvent::Changed) => {
                            pause = LISTEN_AGAIN;
                            is_connected = doorbell.send(Message::ServerChanged).is_ok();
                        }
                        Ok(ServerEvent::PeopleChanged) => {
                            pause = LISTEN_AGAIN;
                            is_connected = doorbell.send(Message::PeopleChanged).is_ok();
                        }
                        Ok(ServerEvent::Ping) => pause = LISTEN_AGAIN,
                        Err(error) => {
                            log::debug!("the connection for changes ended: {error}");
                            break;
                        }
                    }
                    if !is_connected
                        || !matches!(stopped.try_recv(), Err(mpsc::TryRecvError::Empty))
                    {
                        return;
                    }
                }
                if doorbell.send(Message::Listening(false)).is_err() {
                    return;
                }
            }
            Err(error) => log::debug!("no connection for changes: {error}"),
        }
        if !matches!(stopped.recv_timeout(pause), Err(RecvTimeoutError::Timeout)) {
            return;
        }
        pause = (pause * 2).min(LISTEN_AGAIN_AT_MOST);
    }
}
