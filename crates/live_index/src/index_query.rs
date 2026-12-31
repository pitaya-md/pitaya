use std::sync::Arc;

use gpui::{AppContext, Context, Entity, EventEmitter, Subscription, Task};
use notes_index::Snapshot;

use crate::LiveIndex;

type Query<T> = Arc<dyn Fn(&Snapshot) -> T + Send + Sync>;

/// A question to the index that takes longer than a frame may.
///
/// It runs in the background, and only when a view asks for it after the index changed. The
/// last result stays until the next one is ready.
pub struct IndexQuery<T> {
    index: Entity<LiveIndex>,
    query: Query<T>,
    result: Option<T>,
    /// The revision of the index that the last run started from.
    asked: Option<u64>,
    running: Option<Task<()>>,
    _changes: Subscription,
}

/// [`IndexQuery::latest`] is another one now.
pub struct Answered;

impl<T: 'static> EventEmitter<Answered> for IndexQuery<T> {}

impl<T: PartialEq + Send + 'static> IndexQuery<T> {
    pub fn new(
        index: &Entity<LiveIndex>,
        query: impl Fn(&Snapshot) -> T + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            index: index.clone(),
            query: Arc::new(query),
            result: None,
            asked: None,
            running: None,
            _changes: cx.observe(index, |this, index, cx| {
                if this.running.is_none() && this.asked != Some(index.read(cx).revision()) {
                    cx.notify();
                }
            }),
        }
    }

    /// Asks something else. The last result stays until the new one is ready.
    pub fn ask(
        &mut self,
        query: impl Fn(&Snapshot) -> T + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) {
        self.query = Arc::new(query);
        self.asked = None;
        self.running = None;
        cx.notify();
    }

    /// The last result.
    pub fn latest(&self) -> Option<&T> {
        self.result.as_ref()
    }

    /// Runs the query if the index changed. Call it from `render`: a view that is not on the screen
    /// costs nothing.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let index = self.index.read(cx);
        let revision = index.revision();
        let Some(snapshot) = index.snapshot().cloned() else {
            return;
        };
        if self.running.is_some() || self.asked == Some(revision) {
            return;
        }
        self.asked = Some(revision);
        let query = self.query.clone();
        let run = cx.background_spawn(async move { query(&snapshot) });
        self.running = Some(cx.spawn(async move |this, cx| {
            let result = run.await;
            this.update(cx, |this, cx| {
                this.running = None;
                if this.result.as_ref() != Some(&result) {
                    this.result = Some(result);
                    cx.emit(Answered);
                    cx.notify();
                } else if this.asked != Some(this.index.read(cx).revision()) {
                    cx.notify();
                }
            })
            .ok();
        }));
    }
}
