use std::{
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use notify::{Config, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher as _};
use rustc_hash::FxHashSet;

use crate::{Error, Origin, Result, VaultEvent, inner::Inner, path::VaultPath, scan::vault_path};

const QUIET: Duration = Duration::from_millis(50);
const LONGEST_BATCH: Duration = Duration::from_millis(500);

/// Follows changes by other programs until dropped. Dropping waits for the thread, so the vault can
/// be opened again right after.
pub(crate) struct Watcher {
    source: Option<RecommendedWatcher>,
    thread: Option<JoinHandle<()>>,
}

pub(crate) struct Subscription {
    source: RecommendedWatcher,
    reports: Receiver<notify::Result<notify::Event>>,
}

#[derive(Default)]
struct Batch {
    locations: FxHashSet<PathBuf>,
    is_incomplete: bool,
}

impl Subscription {
    pub fn new(inner: &Inner) -> Result<Self> {
        let (sender, reports) = mpsc::channel();
        let config = Config::default()
            .with_event_kinds(EventKindMask::CORE)
            .with_follow_symlinks(false);
        let mut source = RecommendedWatcher::new(sender, config)?;
        source.watch(&inner.root, RecursiveMode::Recursive)?;
        Ok(Self { source, reports })
    }

    pub fn start(self, inner: Arc<Inner>) -> Result<Watcher> {
        let reports = self.reports;
        let root = inner.root.clone();
        let thread = thread::Builder::new()
            .name("vault-watcher".into())
            .spawn(move || {
                while let Some(batch) = Batch::receive(&reports) {
                    batch.handle(&inner);
                }
            })
            .map_err(|error| Error::io(&root, error))?;
        Ok(Watcher {
            source: Some(self.source),
            thread: Some(thread),
        })
    }
}

impl Batch {
    fn receive(reports: &Receiver<notify::Result<notify::Event>>) -> Option<Self> {
        let mut batch = Self::default();
        batch.add(reports.recv().ok()?);
        let end = Instant::now() + LONGEST_BATCH;
        loop {
            let patience = QUIET.min(end.saturating_duration_since(Instant::now()));
            match reports.recv_timeout(patience) {
                Ok(report) => batch.add(report),
                Err(RecvTimeoutError::Timeout) => return Some(batch),
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }

    fn add(&mut self, report: notify::Result<notify::Event>) {
        match report {
            Ok(event) => {
                self.is_incomplete |= event.need_rescan();
                self.locations.extend(event.paths);
            }
            Err(error) => {
                log::warn!("vault watcher: {error}");
                self.is_incomplete = true;
            }
        }
    }

    fn handle(self, inner: &Inner) {
        if !inner.is_root_present() {
            inner.send(VaultEvent::RootLost);
            return;
        }
        if self.is_incomplete {
            if let Err(error) = inner.rescan() {
                log::error!("vault rescan: {error}");
            }
            return;
        }
        let root = VaultPath::root();
        let paths = self
            .locations
            .iter()
            .filter_map(|location| vault_path(&inner.root, &root, location))
            .collect();
        inner.reconcile(paths, Origin::External);
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        drop(self.source.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the vault watcher thread panicked");
        }
    }
}
