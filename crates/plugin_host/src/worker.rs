//! A plugin's workers. Each one is a runtime of its own, with the plugin's permissions and limits.

use std::{
    io,
    rc::Rc,
    sync::{Arc, mpsc},
    thread,
};

use crate::{
    bridge::{Bridge, Context, Side},
    engine::Interrupt,
    host::PluginEvent,
    plugin::{Failure, Input, STACK_SIZE, StopReason},
    session::{self, Program},
};

/// How many workers a plugin may have at once.
pub(crate) const MAX_WORKERS: usize = 8;

/// What a worker tells its owner. It goes through the owner's inbox, so that nothing arrives after
/// the owner has stopped.
pub(crate) enum WorkerSignal {
    Message(Vec<u8>),
    Event(PluginEvent),
    Failed(Failure),
    /// `None` when the worker closed itself.
    Stopped(Option<StopReason>),
}

/// A running worker. Dropping this stops it without waiting for it.
pub(crate) struct Worker {
    inbox: mpsc::Sender<Input>,
    interrupt: Interrupt,
}

impl Worker {
    pub(crate) fn spawn(
        context: Arc<Context>,
        id: u32,
        program: Program,
        owner: mpsc::Sender<Input>,
    ) -> io::Result<Self> {
        let (inbox, receiver) = mpsc::channel();
        let worker = Self {
            inbox: inbox.clone(),
            interrupt: Interrupt::default(),
        };
        let interrupt = worker.interrupt.clone();
        thread::Builder::new()
            .name(format!("plugin {} worker {id}", context.id))
            .stack_size(STACK_SIZE)
            .spawn(move || {
                let side = Side::Worker {
                    id,
                    owner: owner.clone(),
                };
                let bridge = Rc::new(Bridge::new(context, side, inbox));
                let reason = session::run(program, &bridge, &receiver, &interrupt);
                let reason = (!bridge.is_closing()).then_some(reason);
                let signal = WorkerSignal::Stopped(reason);
                if owner.send(Input::Worker { id, signal }).is_err() {
                    log::debug!("worker {id} outlived its plugin");
                }
            })?;
        Ok(worker)
    }

    pub(crate) fn post(&self, message: Vec<u8>) {
        if self.inbox.send(Input::Message(message)).is_err() {
            log::debug!("a message reached a worker that has stopped");
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.interrupt.drop_plugin();
        if self.inbox.send(Input::Dropped).is_err() {
            log::debug!("a worker stopped before its plugin let go of it");
        }
    }
}
