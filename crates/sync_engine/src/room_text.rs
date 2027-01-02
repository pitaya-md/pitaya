//! What a computer saw of a shared note while it was with the others all the time. It proves that
//! something new on the server was written elsewhere, and is not an older state of the shared text.

use std::{
    collections::{BTreeSet, hash_map::Entry},
    ops::Bound,
    time::{Duration, SystemTime},
};

use merge::words;
use rustc_hash::{FxHashMap, FxHashSet};
use sync::SyncPath;

use crate::{Engine, lineage::lines};

/// What someone writes in the room gets here within this time after it got to the server in the file.
const LATE: Duration = Duration::from_secs(20);

pub(crate) struct RoomText {
    /// The version that the file was based on when this began. The shared text could already have been
    /// something else by then.
    after: Option<u64>,
    words: BTreeSet<Vec<u8>>,
    /// The first version whose news may still come from the others, and until when. Later ones do not
    /// make the wait longer.
    late: Option<(u64, SystemTime)>,
}

impl RoomText {
    fn hear(&mut self, text: &[u8]) {
        self.words.extend(words(text).map(<[u8]>::to_vec));
    }

    pub(crate) fn shorten_wait(&mut self, now: SystemTime) {
        if let Some((_, until)) = &mut self.late {
            *until = (*until).min(now + LATE);
        }
    }

    /// Whether the text had a word. The server can have got it before it was finished.
    fn had(&self, word: &[u8]) -> bool {
        let next = (Bound::Included(word), Bound::Unbounded);
        let mut next = self.words.range::<[u8], _>(next);
        next.next().is_some_and(|other| other.starts_with(word))
    }

    /// Whether each new line of `there` has something that the text never had, and nothing that it
    /// had since `ancestor`. Then nobody wrote these lines in the shared text.
    fn proves_elsewhere(&self, ancestor: &[u8], there: &[u8]) -> bool {
        let old = copies(ancestor);
        let known: FxHashSet<_> = words(ancestor).collect();
        let mut added = (copies(there).into_iter())
            .filter(|(line, copies)| *copies > old.get(line).copied().unwrap_or_default())
            .peekable();
        let is_new = |line: &[u8]| {
            let mut fresh = words(line).filter(|word| !known.contains(word)).peekable();
            fresh.peek().is_some() && fresh.all(|word| !self.had(word))
        };
        added.peek().is_some() && added.all(|(line, _)| is_new(line))
    }
}

fn copies(text: &[u8]) -> FxHashMap<&[u8], usize> {
    let mut copies = FxHashMap::default();
    for line in lines(text) {
        *copies.entry(line).or_default() += 1;
    }
    copies
}

/// What to do with a version that this computer did not send.
pub(crate) enum News {
    /// It can be an older or a newer state of the shared text.
    Unknown,
    /// Nobody wrote it in the shared text so far, but that can still come.
    MayBeLate(SystemTime),
    /// Someone wrote it while they were not with the others.
    FromElsewhere,
}

impl Engine {
    /// This computer is with the others from now on, or still is.
    pub(crate) fn enter_room(&mut self, path: &SyncPath) {
        let after = self.store.file(path).and_then(|record| record.version);
        if let Entry::Vacant(room) = self.room_texts.entry(path.clone()) {
            room.insert(RoomText {
                after,
                words: BTreeSet::new(),
                late: None,
            });
        }
    }

    pub(crate) fn hear_room(&mut self, path: &SyncPath, text: &[u8]) {
        if let Some(room) = self.room_texts.get_mut(path) {
            room.hear(text);
        }
    }

    /// The file is merged with what the server has, so the next version waits for itself.
    pub(crate) fn end_wait(&mut self, path: &SyncPath) {
        if let Some(room) = self.room_texts.get_mut(path) {
            room.late = None;
        }
    }

    /// `had` is the version that this computer knows, and `ancestor` its text.
    pub(crate) fn news_of(
        &mut self,
        path: &SyncPath,
        (had, ancestor): (u64, &[u8]),
        here: &[u8],
        (newest, there): (u64, &[u8]),
    ) -> News {
        self.hear_room(path, here);
        let now = self.now();
        let is_guess = self.guessed_starts.get(path) == Some(&(had + 1));
        let Some(room) = self.room_texts.get_mut(path) else {
            return News::Unknown;
        };
        if is_guess || Some(had) <= room.after || !room.proves_elsewhere(ancestor, there) {
            return News::Unknown;
        }
        let (first, until) = *room.late.get_or_insert((newest, now + LATE));
        if now < until {
            News::MayBeLate(until)
        } else if first == newest {
            News::FromElsewhere
        } else {
            // The rest came too short a time ago, and the others cannot wait for each version.
            News::Unknown
        }
    }
}
