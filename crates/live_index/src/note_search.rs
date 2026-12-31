use std::ops::Range;

use gpui::{App, AppContext, Entity, Task};
use search::CancelToken;
use vault::VaultPath;

use crate::LiveIndex;

const MOST_NOTES: usize = 50;

/// Finds notes by name while the user types. A new search ends the one before.
pub struct NoteSearch {
    index: Entity<LiveIndex>,
    cancel: CancelToken,
}

pub struct FoundNote {
    pub path: VaultPath,
    /// The parts of [`notes_index::file_label`] that match.
    pub marks: Vec<Range<usize>>,
}

impl NoteSearch {
    pub fn new(index: Entity<LiveIndex>) -> Self {
        Self {
            index,
            cancel: CancelToken::new(),
        }
    }

    /// The best match first, and `preferred` notes before others that match as well.
    pub fn find(
        &mut self,
        query: String,
        preferred: Vec<VaultPath>,
        cx: &App,
    ) -> Task<Vec<FoundNote>> {
        self.cancel.cancel();
        self.cancel = CancelToken::new();
        let cancel = self.cancel.clone();
        let Some(notes) = self.index.read(cx).snapshot().cloned() else {
            return Task::ready(Vec::new());
        };
        cx.background_spawn(async move {
            let found = notes.suggest_files(&query, &preferred, MOST_NOTES, &cancel);
            let found = found.unwrap_or_default().into_iter();
            let notes = found.filter(|found| found.path.is_markdown() && found.alias.is_none());
            notes
                .map(|found| FoundNote {
                    path: found.path.clone(),
                    marks: found.ranges,
                })
                .collect()
        })
    }
}
