use std::{sync::Arc, time::SystemTime};

use rustc_hash::{FxHashMap, FxHashSet};

use crate::{
    document::{Document, Modified, Note},
    segment::{Segment, SegmentView},
    snapshot::{Snapshot, Totals},
};

/// Segments of similar size are joined once this many of them exist.
const MERGE_WIDTH: usize = 8;
/// Bounds the memory that building one segment takes.
const SEGMENT_BODY_BYTES: usize = 16 << 20;

/// The writable index. Hand `snapshot()` to readers, which never wait for a write.
#[derive(Debug, Default)]
pub struct Index {
    segments: Vec<(SegmentKey, SegmentView)>,
    addresses: FxHashMap<Arc<str>, Address>,
    totals: Totals,
    next_key: SegmentKey,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SegmentKey(u64);

#[derive(Clone, Copy, Debug)]
struct Address {
    segment: SegmentKey,
    note: u32,
}

impl Index {
    pub fn new() -> Self {
        Self::default()
    }

    /// `None` when two live notes share an id, which a written index never has.
    pub(crate) fn from_segments(segments: Vec<SegmentView>) -> Option<Self> {
        let mut index = Self::default();
        for view in segments {
            let live = view.live;
            let before = index.addresses.len();
            index.push(view);
            if index.addresses.len() != before + live {
                return None;
            }
        }
        Some(index)
    }

    pub fn len(&self) -> usize {
        self.totals.notes
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn note(&self, id: &str) -> Option<&Arc<Note>> {
        let address = self.addresses.get(id)?;
        let view = self.view(address.segment)?;
        view.segment.notes.get(address.note as usize)
    }

    pub fn snapshot(&self) -> Snapshot {
        let segments = self.segments.iter().map(|(_, view)| view.clone());
        Snapshot::new(segments.collect(), self.totals)
    }

    pub fn insert(&mut self, documents: impl IntoIterator<Item = Document>) {
        let mut batch = Vec::new();
        let mut bytes = 0;
        for document in documents {
            bytes += document.body.len();
            batch.push(document);
            if bytes >= SEGMENT_BODY_BYTES {
                self.push(SegmentView::new(Segment::build(std::mem::take(&mut batch))));
                bytes = 0;
            }
        }
        if !batch.is_empty() {
            self.push(SegmentView::new(Segment::build(batch)));
        }
        self.tidy();
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let removed = self.detach(id);
        self.tidy();
        removed
    }

    pub fn remove_folder(&mut self, folder: &str) -> usize {
        let folder = folder.trim_matches('/');
        self.remove_where(|note| {
            note.path
                .strip_prefix(folder)
                .is_some_and(|rest| folder.is_empty() || rest.starts_with('/'))
        })
    }

    /// Drops every word that only removed notes had. Without this, they stay until enough of the
    /// notes beside them are gone.
    pub fn purge(&mut self) {
        let (kept, sparse): (Vec<_>, Vec<_>) = std::mem::take(&mut self.segments)
            .into_iter()
            .partition(|(_, view)| view.live == view.segment.notes.len());
        self.segments = kept;
        for (_, view) in sparse {
            self.replace_merged(Segment::merge(&[view]));
        }
    }

    /// Matches the index to the notes on disk after a load: drops the ones that are gone and
    /// returns the ids that must be inserted again because they are new or were modified.
    pub fn reconcile<'a>(
        &mut self,
        on_disk: impl IntoIterator<Item = (&'a str, SystemTime)>,
    ) -> Vec<&'a str> {
        let mut present = FxHashSet::default();
        let mut stale = Vec::new();
        for (id, modified) in on_disk {
            present.insert(id);
            let is_current = self
                .note(id)
                .is_some_and(|note| Modified::from(note.modified) == Modified::from(modified));
            if !is_current {
                stale.push(id);
            }
        }
        self.remove_where(|note| !present.contains(&*note.id));
        stale
    }

    fn remove_where(&mut self, test: impl Fn(&Note) -> bool) -> usize {
        let removed: Vec<Arc<str>> = self
            .segments
            .iter()
            .flat_map(|(_, view)| {
                let notes = view.segment.notes.iter().enumerate();
                notes.filter(|(index, note)| view.is_live(*index as u32) && test(note))
            })
            .map(|(_, note)| Arc::clone(&note.id))
            .collect();
        for id in &removed {
            self.detach(id);
        }
        self.tidy();
        removed.len()
    }

    fn view(&self, key: SegmentKey) -> Option<&SegmentView> {
        let found = self.segments.iter().find(|(other, _)| *other == key);
        found.map(|(_, view)| view)
    }

    fn push(&mut self, view: SegmentView) {
        let key = self.next_key;
        self.next_key = SegmentKey(key.0 + 1);
        let segment = Arc::clone(&view.segment);
        let live: Vec<bool> = (0..segment.notes.len())
            .map(|note| view.is_live(note as u32))
            .collect();
        self.segments.push((key, view));
        for (index, note) in segment.notes.iter().enumerate() {
            if !live[index] {
                continue;
            }
            self.detach(&note.id);
            self.totals.add(&segment.lengths[index]);
            let address = Address {
                segment: key,
                note: index as u32,
            };
            self.addresses.insert(Arc::clone(&note.id), address);
        }
    }

    fn detach(&mut self, id: &str) -> bool {
        let Some(address) = self.addresses.remove(id) else {
            return false;
        };
        let mut segments = self.segments.iter_mut();
        if let Some((_, view)) = segments.find(|(key, _)| *key == address.segment) {
            view.remove(address.note);
            self.totals
                .subtract(&view.segment.lengths[address.note as usize]);
        }
        true
    }

    fn tidy(&mut self) {
        self.segments.retain(|(_, view)| view.live > 0);
        while let Some(group) = self.merge_candidates() {
            let mut merged = Vec::with_capacity(group.len());
            self.segments.retain(|(key, view)| {
                let is_merged = group.contains(key);
                if is_merged {
                    merged.push(view.clone());
                }
                !is_merged
            });
            self.replace_merged(Segment::merge(&merged));
        }
    }

    fn replace_merged(&mut self, segment: Segment) {
        let key = self.next_key;
        self.next_key = SegmentKey(key.0 + 1);
        for (index, note) in segment.notes.iter().enumerate() {
            if let Some(address) = self.addresses.get_mut(&note.id) {
                *address = Address {
                    segment: key,
                    note: index as u32,
                };
            }
        }
        self.segments.push((key, SegmentView::new(segment)));
    }

    fn merge_candidates(&self) -> Option<Vec<SegmentKey>> {
        let sparse = self
            .segments
            .iter()
            .find(|(_, view)| view.live * 2 < view.segment.notes.len());
        if let Some((key, _)) = sparse {
            return Some(vec![*key]);
        }
        let tier = |view: &SegmentView| view.live.ilog(MERGE_WIDTH);
        self.segments.iter().find_map(|(_, view)| {
            let group: Vec<SegmentKey> = self
                .segments
                .iter()
                .filter(|(_, other)| tier(other) == tier(view))
                .map(|(key, _)| *key)
                .collect();
            (group.len() >= MERGE_WIDTH).then_some(group)
        })
    }
}
