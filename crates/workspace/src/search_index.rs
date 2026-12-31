use std::{
    path::PathBuf,
    time::{Duration, SystemTime},
};

use async_channel::{Receiver, Sender};
use futures::{FutureExt, select_biased};
use gpui::{AppContext, BackgroundExecutor, Context, Task};
use search::Index;
use settings::Exclusions;
use vault::{Change, Vault, VaultPath};

/// How long the index has to stay the same before it is written to disk.
const SAVE_DELAY: Duration = Duration::from_secs(10);
/// How many notes are read before the results of the search include them.
const BATCH: usize = 1024;

/// The full-text index of a vault. One background task owns and updates it, and everyone else
/// reads its latest snapshot.
pub struct SearchIndex {
    snapshot: search::Snapshot,
    waiting: usize,
    updates: Sender<Update>,
    _worker: Task<()>,
    _publisher: Task<()>,
}

struct Update {
    kind: UpdateKind,
    files: vault::Snapshot,
}

enum UpdateKind {
    Files(Vec<Change>),
    Exclusions(Exclusions),
}

struct Published {
    snapshot: search::Snapshot,
    waiting: usize,
}

impl SearchIndex {
    pub(crate) fn new(
        vault: Vault,
        files: vault::Snapshot,
        exclusions: Exclusions,
        cx: &mut Context<Self>,
    ) -> Self {
        let (updates, receiver) = async_channel::unbounded();
        let (publish, published) = async_channel::unbounded();
        let notes = exclusions.visible(&files);
        let waiting = notes.filter(|entry| is_note(entry.path())).count();
        let worker = Worker {
            file: vault.location().join(".pitaya/cache/search.index"),
            vault,
            index: Index::new(),
            exclusions,
            stale: Vec::new(),
            executor: cx.background_executor().clone(),
            publish,
        };
        let publisher = cx.spawn(async move |this, cx| {
            while let Ok(Published { snapshot, waiting }) = published.recv().await {
                let updated = this.update(cx, |this, cx| {
                    this.snapshot = snapshot;
                    this.waiting = waiting;
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        Self {
            snapshot: search::Snapshot::default(),
            waiting,
            updates,
            _worker: cx.background_spawn(worker.run(files, receiver)),
            _publisher: publisher,
        }
    }

    pub fn snapshot(&self) -> &search::Snapshot {
        &self.snapshot
    }

    /// How many notes the results do not include yet.
    pub fn waiting(&self) -> usize {
        self.waiting
    }

    pub(crate) fn files_changed(&self, changes: Vec<Change>, files: vault::Snapshot) {
        self.send(UpdateKind::Files(changes), files);
    }

    pub(crate) fn exclude(&self, exclusions: Exclusions, files: vault::Snapshot) {
        self.send(UpdateKind::Exclusions(exclusions), files);
    }

    fn send(&self, kind: UpdateKind, files: vault::Snapshot) {
        if self.updates.try_send(Update { kind, files }).is_err() {
            log::error!("the search index stopped");
        }
    }
}

struct Worker {
    vault: Vault,
    file: PathBuf,
    index: Index,
    exclusions: Exclusions,
    stale: Vec<VaultPath>,
    executor: BackgroundExecutor,
    publish: Sender<Published>,
}

impl Worker {
    async fn run(mut self, files: vault::Snapshot, updates: Receiver<Update>) {
        self.load(&files);
        let mut is_saved = self.stale.is_empty();
        self.publish();
        loop {
            while let Ok(update) = updates.try_recv() {
                self.apply(update);
            }
            if !self.stale.is_empty() {
                self.index_batch();
                self.publish();
                is_saved = false;
                continue;
            }
            let update = if is_saved {
                updates.recv().await
            } else {
                select_biased! {
                    update = updates.recv().fuse() => update,
                    () = self.executor.timer(SAVE_DELAY).fuse() => {
                        self.save();
                        is_saved = true;
                        continue;
                    }
                }
            };
            let Ok(update) = update else {
                if !is_saved {
                    self.save();
                }
                return;
            };
            self.apply(update);
            self.publish();
            is_saved = false;
        }
    }

    fn load(&mut self, files: &vault::Snapshot) {
        self.index = Index::load(&self.file).unwrap_or_else(|error| {
            log::info!("building the search index: {error}");
            Index::new()
        });
        self.reconcile(files);
    }

    /// Makes the index hold the notes that the search shows, and nothing else.
    fn reconcile(&mut self, files: &vault::Snapshot) {
        let notes: Vec<(&VaultPath, SystemTime)> = self
            .exclusions
            .visible(files)
            .filter(|entry| is_note(entry.path()))
            .filter_map(|entry| Some((entry.path(), entry.stamp()?.modified)))
            .collect();
        let on_disk = notes.iter().map(|(path, time)| (path.as_str(), *time));
        let stale = self.index.reconcile(on_disk);
        let stale = stale.into_iter();
        self.stale
            .extend(stale.filter_map(|id| VaultPath::parse(id).ok()));
        self.keep_visible();
    }

    fn keep_visible(&mut self) {
        self.stale
            .retain(|path| is_note(path) && !self.exclusions.covers(path));
        self.stale.sort_unstable();
        self.stale.dedup();
    }

    fn apply(&mut self, Update { kind, files }: Update) {
        let changes = match kind {
            UpdateKind::Files(changes) => changes,
            UpdateKind::Exclusions(exclusions) => {
                self.exclusions = exclusions;
                return self.reconcile(&files);
            }
        };
        for change in changes {
            match change {
                Change::Added(entry) | Change::Modified { entry, .. } => {
                    self.stale.push(entry.path().clone());
                }
                Change::Removed(entry) => {
                    self.index.remove(entry.path().as_str());
                }
                Change::Renamed { from, to } => {
                    self.index.remove(from.as_str());
                    self.index.remove_folder(from.as_str());
                    if let Some(entry) = files.entry(&to) {
                        let moved = std::iter::once(entry).chain(entry.descendants());
                        self.stale.extend(moved.map(|entry| entry.path().clone()));
                    }
                }
            }
        }
        self.keep_visible();
    }

    fn index_batch(&mut self) {
        let batch = self.stale.split_off(self.stale.len().saturating_sub(BATCH));
        for path in &batch {
            self.index.remove(path.as_str());
        }
        let documents = batch.iter().filter_map(|path| match self.vault.read(path) {
            Ok(note) => Some(search_document(&note)),
            Err(error) => {
                log::debug!("left out of the search index: {error}");
                None
            }
        });
        let documents: Vec<_> = documents.collect();
        self.index.insert(documents);
    }

    fn publish(&self) {
        let published = Published {
            snapshot: self.index.snapshot(),
            waiting: self.stale.len(),
        };
        self.publish.try_send(published).ok();
    }

    fn save(&self) {
        if let Err(error) = self.index.snapshot().save(&self.file) {
            log::warn!("{error}");
        }
    }
}

fn is_note(path: &VaultPath) -> bool {
    path.is_markdown()
}

fn search_document(note: &vault::Note) -> search::Document {
    let parsed = markdown::Document::parse(&note.text);
    let parsed = parsed.inspect_err(|error| log::debug!("{}: {error}", note.path));
    let parsed = parsed.ok();
    let frontmatter = parsed.as_ref().and_then(markdown::Document::frontmatter);
    let properties = frontmatter.and_then(|frontmatter| frontmatter.properties().ok());
    search::Document {
        id: note.path.as_str().to_owned(),
        title: note.path.split_extension().0.to_owned(),
        path: note.path.as_str().to_owned(),
        body: note.text[frontmatter.map_or(0, |frontmatter| frontmatter.range().end)..].to_owned(),
        tags: parsed
            .as_ref()
            .map(|parsed| parsed.tag_names(&note.text))
            .unwrap_or_default(),
        properties: properties.into_iter().flatten().flat_map(texts).collect(),
        modified: note.stamp.modified,
    }
}

fn texts(property: &markdown::Property) -> Vec<(String, String)> {
    let values = match &property.value {
        markdown::Value::List(items) => items.as_slice(),
        value => std::slice::from_ref(value),
    };
    let texts = values.iter().map(|value| value.to_text().into_owned());
    texts.map(|text| (property.key.clone(), text)).collect()
}
