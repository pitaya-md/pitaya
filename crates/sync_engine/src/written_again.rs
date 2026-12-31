//! Lines of a shared note that went away and came back before the server got the text in between.
//! Someone else can have seen that they were gone, and the file here looks as if nothing happened to
//! them. So a version without them deletes nothing: they were written after it.

use rustc_hash::FxHashSet;
use sync::SyncPath;

use crate::{Engine, lineage::lines};

#[derive(Default)]
pub(crate) struct Absences {
    /// The version that the file is based on.
    since: Option<u64>,
    now: FxHashSet<Vec<u8>>,
    /// The lines that were not there at some time after they had been.
    gone: FxHashSet<Vec<u8>>,
}

impl Engine {
    pub(crate) fn hear_absences(&mut self, path: &SyncPath, text: &[u8]) {
        let since = self.store.file(path).and_then(|record| record.version);
        let known = self.absences.entry(path.clone()).or_default();
        if known.since != since {
            known.since = since;
            known.gone.clear();
        }
        let now: FxHashSet<_> = lines(text).map(<[u8]>::to_vec).collect();
        known.gone.extend(known.now.difference(&now).cloned());
        known.now = now;
    }

    /// The lines of `here` that were written again since the version that this computer knows, and
    /// that `there` lacks.
    pub(crate) fn written_again<'a>(
        &self,
        path: &SyncPath,
        here: &'a [u8],
        there: &[u8],
    ) -> FxHashSet<&'a [u8]> {
        let since = self.store.file(path).and_then(|record| record.version);
        let known = self.absences.get(path).filter(|known| known.since == since);
        let Some(known) = known.filter(|known| !known.gone.is_empty()) else {
            return FxHashSet::default();
        };
        let there: FxHashSet<_> = lines(there).collect();
        lines(here)
            .filter(|line| known.gone.contains(*line) && !there.contains(line))
            .collect()
    }
}

/// The text without all copies of some lines.
pub(crate) fn without(text: &[u8], gone: &FxHashSet<&[u8]>) -> Vec<u8> {
    text.split_inclusive(|byte| *byte == b'\n')
        .filter(|line| !gone.contains(line.trim_ascii_end()))
        .flatten()
        .copied()
        .collect()
}
