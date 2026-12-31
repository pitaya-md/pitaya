use std::{
    mem,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use futures::{
    FutureExt,
    channel::oneshot,
    future::{self, Shared},
};
use gpui::{AppContext, Context, SharedString, Subscription, Task};
use settings::{DeviceFile, DeviceSettings, Error, SettingsFile, VaultFile};
use vault::Vault;

type Change<T> = dyn Fn(&mut T) + Send + Sync;
type Changes<T> = Arc<Mutex<Vec<Box<Change<T>>>>>;

/// How long a change waits after the one before it was written. A slider that moves makes many.
const PAUSE: Duration = Duration::from_millis(250);

/// Where settings come from. Both methods block.
pub(crate) trait Source<T>: Send + Sync {
    fn load(&self) -> Result<T, Error>;
    fn update(&self, change: &Change<T>) -> Result<T, Error>;
}

impl<T: VaultFile> Source<T> for Vault {
    fn load(&self) -> Result<T, Error> {
        T::load(self)
    }

    fn update(&self, change: &Change<T>) -> Result<T, Error> {
        T::update(self, change)
    }
}

impl Source<DeviceSettings> for DeviceFile {
    fn load(&self) -> Result<DeviceSettings, Error> {
        self.load()
    }

    fn update(&self, change: &Change<DeviceSettings>) -> Result<DeviceSettings, Error> {
        self.update(change)
    }
}

/// One settings file. A change shows at once and reaches the file in the background.
///
/// Observe the entity to follow the settings: it notifies when they change, whoever changed them.
pub struct SettingsStore<T> {
    source: Arc<dyn Source<T>>,
    current: T,
    /// What the file held when it was last read or written without an error.
    stored: T,
    failure: Option<SharedString>,
    /// How many times the file is still to be read or written.
    waiting: usize,
    queue: Shared<Task<()>>,
    /// The changes that the next write takes to the file.
    unwritten: Changes<T>,
    pause: Shared<Task<()>>,
    /// Ends every pause when it is dropped.
    keeps_pausing: Option<oneshot::Sender<()>>,
    stops_pausing: Shared<oneshot::Receiver<()>>,
    _subscriptions: [Subscription; 2],
}

impl<T: SettingsFile + Send + 'static> SettingsStore<T> {
    pub(crate) fn new(
        source: Arc<dyn Source<T>>,
        loaded: Result<T, Error>,
        cx: &mut Context<Self>,
    ) -> Self {
        let finish_writing = cx.on_app_quit(|this, _| {
            this.keeps_pausing = None;
            this.queue.clone()
        });
        let (keeps_pausing, stops_pausing) = oneshot::channel();
        let close = cx.on_release(|this, cx| {
            let source = Arc::clone(&this.source);
            cx.background_spawn(async move { drop(source) }).detach();
        });
        let mut this = Self {
            source,
            current: T::default(),
            stored: T::default(),
            failure: None,
            waiting: 0,
            queue: Task::ready(()).shared(),
            unwritten: Arc::default(),
            pause: Task::ready(()).shared(),
            keeps_pausing: Some(keeps_pausing),
            stops_pausing: stops_pausing.shared(),
            _subscriptions: [finish_writing, close],
        };
        this.settle(loaded);
        this
    }

    pub fn get(&self) -> &T {
        &self.current
    }

    /// Why the file could not be read or written the last time. The settings are then the last ones
    /// that worked.
    pub fn failure(&self) -> Option<&SharedString> {
        self.failure.as_ref()
    }

    /// `change` also runs on what the file holds, so it must set values and not count on others.
    pub fn update(
        &mut self,
        change: impl Fn(&mut T) + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) {
        let before = self.current.clone();
        change(&mut self.current);
        if self.current == before {
            return;
        }
        cx.notify();
        let unwritten = Arc::clone(&self.unwritten);
        let is_first = {
            let mut unwritten = unwritten.lock().unwrap_or_else(PoisonError::into_inner);
            unwritten.push(Box::new(change));
            unwritten.len() == 1
        };
        if !is_first {
            return;
        }
        let pause = self.pause.clone();
        self.enqueue(
            pause,
            move |source| {
                let changes = {
                    let mut unwritten = unwritten.lock().unwrap_or_else(PoisonError::into_inner);
                    mem::take(&mut *unwritten)
                };
                source.update(&move |settings| changes.iter().for_each(|change| change(settings)))
            },
            cx,
        );
        let (written, stop) = (self.queue.clone(), self.stops_pausing.clone());
        let executor = cx.background_executor().clone();
        let pause = cx.background_spawn(async move {
            written.await;
            future::select(executor.timer(PAUSE), stop).await;
        });
        self.pause = pause.shared();
    }

    /// Reads the file again, because another program may have changed it.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.enqueue(future::ready(()), |source| source.load(), cx);
    }

    /// Works on the file after everything that was asked before, and after `wait`.
    fn enqueue(
        &mut self,
        wait: impl Future<Output = ()> + Send + 'static,
        work: impl FnOnce(&dyn Source<T>) -> Result<T, Error> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let source = Arc::clone(&self.source);
        let previous = self.queue.clone();
        let (sender, result) = oneshot::channel();
        let queue = cx.background_spawn(async move {
            previous.await;
            wait.await;
            // The receiver is gone when the store is, and nobody needs the result then.
            sender.send(work(&*source)).ok();
        });
        self.queue = queue.shared();
        self.waiting += 1;
        let queue = self.queue.clone();
        cx.spawn(async move |this, cx| {
            queue.await;
            let Ok(result) = result.await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.waiting -= 1;
                if this.settle(result) {
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Returns whether anything is different now.
    fn settle(&mut self, result: Result<T, Error>) -> bool {
        let failure = match result {
            Ok(stored) => {
                self.stored = stored;
                None
            }
            Err(error) => {
                log::error!("{error}");
                Some(SharedString::from(error.to_string()))
            }
        };
        let is_ahead = self.waiting > 0;
        let is_changed = self.failure != failure || (!is_ahead && self.current != self.stored);
        self.failure = failure;
        if !is_ahead {
            self.current.clone_from(&self.stored);
        }
        is_changed
    }
}
