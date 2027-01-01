use std::time::Duration;

use gpui::{App, AppContext, Context, Entity, EventEmitter, Subscription, Task};
use live_index::{Answered, IndexQuery, LiveIndex};
use markdown::Date;
use notes_index::Snapshot;

const DAY_CHECK: Duration = Duration::from_secs(30);

/// What the index says about the tasks of today, which is something else after midnight.
pub struct TodaysTasks<T> {
    query: Entity<IndexQuery<Option<T>>>,
    read: fn(&Snapshot, Date) -> T,
    today: Option<Date>,
    _subscriptions: [Subscription; 2],
    _midnight: Task<()>,
}

impl<T: 'static> EventEmitter<Answered> for TodaysTasks<T> {}

impl<T: PartialEq + Send + 'static> TodaysTasks<T> {
    pub fn new(
        index: &Entity<LiveIndex>,
        read: fn(&Snapshot, Date) -> T,
        cx: &mut Context<Self>,
    ) -> Self {
        let today = date_picker::today();
        let query = cx.new(|cx| IndexQuery::new(index, Self::question(read, today), cx));
        Self {
            _subscriptions: [
                cx.observe(&query, |_, _, cx| cx.notify()),
                cx.subscribe(&query, |_, _, _: &Answered, cx| cx.emit(Answered)),
            ],
            query,
            read,
            today,
            _midnight: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(DAY_CHECK).await;
                    let checked = this.update(cx, |this, cx| {
                        if this.today != date_picker::today() {
                            cx.notify();
                        }
                    });
                    if checked.is_err() {
                        return;
                    }
                }
            }),
        }
    }

    fn question(
        read: fn(&Snapshot, Date) -> T,
        today: Option<Date>,
    ) -> impl Fn(&Snapshot) -> Option<T> + Send + Sync + use<T> {
        move |notes| Some(read(notes, today?))
    }

    pub fn latest<'a>(&self, cx: &'a App) -> Option<&'a T> {
        self.query.read(cx).latest()?.as_ref()
    }

    /// Call it from `render`, as [`IndexQuery::refresh`].
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let today = date_picker::today();
        self.query.update(cx, |query, cx| {
            if self.today != today {
                self.today = today;
                query.ask(Self::question(self.read, today), cx);
            }
            query.refresh(cx);
        });
    }
}
