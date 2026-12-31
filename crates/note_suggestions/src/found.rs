use std::ops::Range;

use gpui::{App, AppContext, Task};
use markdown_ui::{Accept, Suggestion, Suggestions};
use search::{CancelToken, Cancelled};
use ui::Icon;

/// A suggestion as a search in the background makes it.
pub struct Found<T> {
    pub label: String,
    pub highlights: Vec<Range<usize>>,
    pub detail: Option<String>,
    pub icon: Option<Icon>,
    /// What taking it puts into the note.
    pub taken: T,
}

/// What the list of a search looks like.
pub struct Look {
    pub range: Range<usize>,
    pub selects_first: bool,
}

/// Stops a search that nobody waits for any more.
struct CancelOnDrop(CancelToken);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

/// Searches in the background and lists what it finds.
pub fn search<T: Send + 'static>(
    look: Look,
    find: impl FnOnce(&CancelToken) -> Result<Vec<Found<T>>, Cancelled> + Send + 'static,
    accept: impl Fn(T) -> Accept + 'static,
    cx: &App,
) -> Task<Option<Suggestions>> {
    let cancel = CancelToken::new();
    let guard = CancelOnDrop(cancel.clone());
    let found = cx.background_spawn(async move { find(&cancel) });
    cx.spawn(async move |_| {
        let found = found.await;
        drop(guard);
        let items = found.ok()?.into_iter().map(|found| Suggestion {
            highlights: found.highlights,
            detail: found.detail.map(Into::into),
            icon: found.icon,
            ..Suggestion::new(found.label, accept(found.taken))
        });
        Some(Suggestions {
            items: items.collect(),
            range: look.range,
            selects_first: look.selects_first,
        })
    })
}
