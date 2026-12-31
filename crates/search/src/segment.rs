use std::{cmp::Ordering, sync::Arc};

use rustc_hash::FxHashMap;

use crate::{
    codec::{Reader, write_varint},
    distance::Comparison,
    document::{Document, Note},
    plain_text::PlainText,
    query::{TermPattern, TermScore},
    tokens::for_each_token,
};

pub(crate) const FIELDS: usize = 5;
pub(crate) type FieldLengths = [u32; FIELDS];

#[derive(Clone, Copy, Debug)]
pub(crate) enum Field {
    Title,
    Aliases,
    Tags,
    Properties,
    Body,
}

/// Immutable. Notes are numbered by their place in `notes`.
#[derive(Debug)]
pub(crate) struct Segment {
    pub notes: Vec<Arc<Note>>,
    pub lengths: Vec<FieldLengths>,
    pub terms: Dictionary,
    pub postings: PostingStore,
}

#[derive(Clone, Debug)]
pub(crate) struct SegmentView {
    pub segment: Arc<Segment>,
    pub removed: Arc<Vec<u64>>,
    pub live: usize,
}

/// Terms in byte order.
#[derive(Debug, Default)]
pub(crate) struct Dictionary {
    pub text: String,
    /// `ends[i]` is where term `i` stops in `text`.
    pub ends: Vec<u32>,
    /// How many leading bytes each term has in common with the one before it, at most
    /// `MAX_SHARED`.
    shared: Vec<u8>,
}

/// One block for each term, in term order. `ends[i]` is where block `i` stops in `bytes`.
///
/// A block is a mask of the fields that hold the term, then a list for each of those fields: the
/// byte lengths of its two streams, the stream of notes and counts, and the stream of positions.
#[derive(Debug, Default)]
pub(crate) struct PostingStore {
    pub bytes: Vec<u8>,
    pub ends: Vec<u64>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct PostingList<'a> {
    pub field: usize,
    entries: Reader<'a>,
    positions: Reader<'a>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Posting {
    pub note: u32,
    pub count: u32,
}

/// Leaves the high bit of each byte free for `next_without_prefix`.
const MAX_SHARED: usize = 127;

fn shared_prefix(left: &str, right: &str) -> u8 {
    let pairs = left.bytes().zip(right.bytes()).take(MAX_SHARED);
    pairs.take_while(|(left, right)| left == right).count() as u8
}

impl Dictionary {
    /// `None` unless `ends` cuts the text into terms in ascending order.
    pub fn new(text: String, ends: Vec<u32>) -> Option<Self> {
        let mut shared = Vec::with_capacity(ends.len());
        let mut last = "";
        let mut start = 0;
        for end in &ends {
            let term = text.get(start..*end as usize)?;
            if term <= last {
                return None;
            }
            shared.push(shared_prefix(last, term));
            last = term;
            start = *end as usize;
        }
        Some(Self { text, ends, shared })
    }

    pub fn len(&self) -> usize {
        self.ends.len()
    }

    pub fn get(&self, index: usize) -> &str {
        let start = index.checked_sub(1).map_or(0, |before| self.ends[before]);
        self.text
            .get(start as usize..self.ends[index] as usize)
            .unwrap_or_default()
    }

    pub fn find(&self, term: &str) -> Option<usize> {
        let index = self.lower_bound(term);
        (index < self.len() && self.get(index) == term).then_some(index)
    }

    /// Also visits `None` between candidates, so that the caller can stop a long scan.
    pub fn for_each_match<E>(
        &self,
        pattern: &mut TermPattern<'_>,
        mut visit: impl FnMut(Option<(usize, TermScore)>) -> Result<(), E>,
    ) -> Result<(), E> {
        if !pattern.accepts_prefix() {
            return match self.find(pattern.term) {
                Some(index) => visit(Some((index, TermScore::Exact))),
                None => Ok(()),
            };
        }
        let first = self.lower_bound(pattern.term);
        let mut index = first;
        while index < self.len()
            && let Some(score) = pattern.score_prefix(self.get(index))
        {
            visit(Some((index, score)))?;
            index += 1;
        }
        let prefixed = first..index;
        let mut index = 0;
        let mut shared = 0;
        while index < self.len() {
            shared = shared.min(usize::from(self.shared[index]));
            if prefixed.contains(&index) {
                index += 1;
                continue;
            }
            visit(None)?;
            index = match pattern.compare_typo(self.get(index), shared) {
                None => break,
                Some(Comparison::Within(distance)) => {
                    visit(Some((index, pattern.typo_score(distance))))?;
                    index + 1
                }
                Some(Comparison::Beyond) => index + 1,
                Some(Comparison::BeyondPrefix(length)) => self.next_without_prefix(index, length),
            };
            shared = usize::MAX;
        }
        Ok(())
    }

    /// The first term after `index` that shares fewer than `length` bytes with it.
    fn next_without_prefix(&self, index: usize, length: usize) -> usize {
        const HIGH_BITS: u64 = 0x8080_8080_8080_8080;
        const EACH_BYTE: u64 = 0x0101_0101_0101_0101;
        let start = index + 1;
        if length > MAX_SHARED {
            return start;
        }
        let (words, tail) = self.shared[start..].as_chunks::<8>();
        let threshold = EACH_BYTE * length as u64;
        for (word, shared) in words.iter().enumerate() {
            // A byte keeps its high bit when it is at least the threshold.
            let below = !((u64::from_le_bytes(*shared) | HIGH_BITS) - threshold) & HIGH_BITS;
            if below != 0 {
                return start + word * 8 + below.trailing_zeros() as usize / 8;
            }
        }
        let within = |shared: &&u8| usize::from(**shared) >= length;
        start + words.len() * 8 + tail.iter().take_while(within).count()
    }

    fn lower_bound(&self, term: &str) -> usize {
        let (mut low, mut high) = (0, self.len());
        while low < high {
            let middle = low + (high - low) / 2;
            if self.get(middle) < term {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }

    fn push(&mut self, term: &str) {
        let last = self.len().checked_sub(1).map_or("", |last| self.get(last));
        self.shared.push(shared_prefix(last, term));
        self.text.push_str(term);
        self.ends.push(self.text.len() as u32);
    }
}

impl PostingStore {
    pub fn lists(&self, term: usize) -> impl Iterator<Item = PostingList<'_>> {
        let start = term.checked_sub(1).map_or(0, |before| self.ends[before]);
        let block = self
            .bytes
            .get(start as usize..self.ends[term] as usize)
            .unwrap_or_default();
        let (mask, rest) = block
            .split_first()
            .map_or((0, block), |(m, rest)| (*m, rest));
        let mut reader = Reader::new(rest);
        (0..FIELDS)
            .filter(move |field| mask & (1 << field) != 0)
            .map_while(move |field| {
                let entries = reader.number()?;
                let positions = reader.number()?;
                Some(PostingList {
                    field,
                    entries: Reader::new(reader.take(entries)?),
                    positions: Reader::new(reader.take(positions)?),
                })
            })
    }
}

impl<'a> PostingList<'a> {
    pub fn postings(&self) -> impl Iterator<Item = Posting> + use<'a> {
        let mut entries = self.entries;
        let mut note = 0u32;
        std::iter::from_fn(move || {
            let entry = entries.varint()?;
            note = note.checked_add(u32::try_from(entry >> 1).ok()?)?;
            let count = if entry & 1 == 1 { 1 } else { entries.number()? };
            Some(Posting { note, count })
        })
    }

    pub fn with_positions(&self) -> impl Iterator<Item = (Posting, &'a [u8])> + 'a {
        let mut positions = self.positions;
        self.postings()
            .map_while(move |posting| Some((posting, positions.take_varints(posting.count)?)))
    }
}

pub(crate) fn decode_positions(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    let mut reader = Reader::new(bytes);
    let mut position = 0u32;
    std::iter::from_fn(move || {
        position = position.checked_add(reader.number()?)?;
        Some(position)
    })
}

#[derive(Default)]
struct ListWriter {
    entries: Vec<u8>,
    positions: Vec<u8>,
    last_note: u32,
}

impl ListWriter {
    fn push(&mut self, posting: Posting, positions: &[u8]) {
        let gap = u64::from(posting.note - self.last_note) << 1;
        self.last_note = posting.note;
        if posting.count == 1 {
            write_varint(&mut self.entries, gap | 1);
        } else {
            write_varint(&mut self.entries, gap);
            write_varint(&mut self.entries, u64::from(posting.count));
        }
        self.positions.extend_from_slice(positions);
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.positions.clear();
        self.last_note = 0;
    }
}

#[derive(Default)]
struct TermWriter {
    terms: Dictionary,
    postings: PostingStore,
    lists: [ListWriter; FIELDS],
}

impl TermWriter {
    fn finish_term(&mut self, term: &str) {
        let filled = |list: &ListWriter| !list.entries.is_empty();
        let mask = (0..FIELDS)
            .filter(|field| filled(&self.lists[*field]))
            .fold(0u8, |mask, field| mask | 1 << field);
        if mask == 0 {
            return;
        }
        let bytes = &mut self.postings.bytes;
        bytes.push(mask);
        for list in &mut self.lists {
            if filled(list) {
                write_varint(bytes, list.entries.len() as u64);
                write_varint(bytes, list.positions.len() as u64);
                bytes.extend_from_slice(&list.entries);
                bytes.extend_from_slice(&list.positions);
            }
            list.clear();
        }
        self.postings.ends.push(bytes.len() as u64);
        self.terms.push(term);
    }

    fn finish(mut self, notes: Vec<Arc<Note>>, lengths: Vec<FieldLengths>) -> Segment {
        self.terms.text.shrink_to_fit();
        self.terms.ends.shrink_to_fit();
        self.terms.shared.shrink_to_fit();
        self.postings.bytes.shrink_to_fit();
        self.postings.ends.shrink_to_fit();
        Segment {
            notes,
            lengths,
            terms: self.terms,
            postings: self.postings,
        }
    }
}

impl SegmentView {
    pub fn new(segment: Segment) -> Self {
        let count = segment.notes.len();
        Self {
            segment: Arc::new(segment),
            removed: Arc::new(vec![0; count.div_ceil(64)]),
            live: count,
        }
    }

    pub fn is_live(&self, note: u32) -> bool {
        let word = self.removed.get(note as usize / 64).copied();
        word.is_some_and(|word| word & (1 << (note % 64)) == 0)
    }

    pub fn remove(&mut self, note: u32) {
        Arc::make_mut(&mut self.removed)[note as usize / 64] |= 1 << (note % 64);
        self.live -= 1;
    }
}

#[derive(Clone, Copy, Default)]
struct Occurrence {
    note: u32,
    position: u32,
}

impl Segment {
    pub fn build(documents: Vec<Document>) -> Self {
        let mut term_ids: FxHashMap<Box<str>, u32> = FxHashMap::default();
        let mut occurrences: Vec<(u32, Field, Occurrence)> = Vec::new();
        let mut notes = Vec::with_capacity(documents.len());
        let mut lengths = Vec::with_capacity(documents.len());
        for (note, document) in documents.into_iter().enumerate() {
            let mut note_lengths = FieldLengths::default();
            let mut add = |field: Field, text: &str| {
                let length = &mut note_lengths[field as usize];
                // A gap between values keeps phrases from matching across them.
                let start = if *length == 0 { 0 } else { *length + 1 };
                let mut position = start;
                for_each_token(text, |term, _| {
                    let next = term_ids.len() as u32;
                    let id = match term_ids.get(term) {
                        Some(id) => *id,
                        None => *term_ids.entry(term.into()).or_insert(next),
                    };
                    let occurrence = Occurrence {
                        note: note as u32,
                        position,
                    };
                    occurrences.push((id, field, occurrence));
                    position += 1;
                });
                if position > start {
                    *length = position;
                }
            };
            add(Field::Title, &document.title);
            for (name, value) in &document.properties {
                let is_alias = ["aliases", "alias"]
                    .iter()
                    .any(|alias| name.eq_ignore_ascii_case(alias));
                let field = if is_alias {
                    Field::Aliases
                } else {
                    Field::Properties
                };
                add(field, value);
            }
            for tag in &document.tags {
                add(Field::Tags, tag);
            }
            add(Field::Body, &PlainText::parse(&document.body).text);
            lengths.push(note_lengths);
            notes.push(Arc::new(Note::new(
                &document.id,
                &document.title,
                &document.path,
                &document.tags.join("\n"),
                document.modified.into(),
            )));
        }

        let mut terms: Vec<(&str, u32)> =
            term_ids.iter().map(|(term, id)| (&**term, *id)).collect();
        terms.sort_unstable();
        let mut starts = vec![0usize; terms.len() * FIELDS + 1];
        let mut ranks = vec![0usize; terms.len()];
        for (rank, (_, id)) in terms.iter().enumerate() {
            ranks[*id as usize] = rank;
        }
        let bucket = |id: u32, field: Field| ranks[id as usize] * FIELDS + field as usize;
        for (id, field, _) in &occurrences {
            starts[bucket(*id, *field) + 1] += 1;
        }
        for index in 1..starts.len() {
            starts[index] += starts[index - 1];
        }
        let mut sorted = vec![Occurrence::default(); occurrences.len()];
        let mut cursors = starts.clone();
        for (id, field, occurrence) in occurrences {
            let cursor = &mut cursors[bucket(id, field)];
            sorted[*cursor] = occurrence;
            *cursor += 1;
        }

        let mut writer = TermWriter::default();
        let mut encoded = Vec::new();
        for (rank, (term, _)) in terms.iter().enumerate() {
            for (field, writer) in writer.lists.iter_mut().enumerate() {
                let slot = rank * FIELDS + field;
                let list = &sorted[starts[slot]..starts[slot + 1]];
                for run in list.chunk_by(|left, right| left.note == right.note) {
                    encoded.clear();
                    let mut last = 0;
                    for occurrence in run {
                        write_varint(&mut encoded, u64::from(occurrence.position - last));
                        last = occurrence.position;
                    }
                    let posting = Posting {
                        note: run[0].note,
                        count: run.len() as u32,
                    };
                    writer.push(posting, &encoded);
                }
            }
            writer.finish_term(term);
        }
        writer.finish(notes, lengths)
    }

    pub fn merge(sources: &[SegmentView]) -> Self {
        const GONE: u32 = u32::MAX;
        let mut notes = Vec::new();
        let mut lengths = Vec::new();
        let renumbered: Vec<Vec<u32>> = sources
            .iter()
            .map(|view| {
                let segment = &view.segment;
                (0..segment.notes.len())
                    .map(|index| {
                        if !view.is_live(index as u32) {
                            return GONE;
                        }
                        notes.push(Arc::clone(&segment.notes[index]));
                        lengths.push(segment.lengths[index]);
                        notes.len() as u32 - 1
                    })
                    .collect()
            })
            .collect();

        let mut writer = TermWriter::default();
        let mut cursors = vec![0usize; sources.len()];
        let mut lowest = Vec::with_capacity(sources.len());
        loop {
            lowest.clear();
            let mut term: Option<&str> = None;
            for (source, view) in sources.iter().enumerate() {
                let segment = &view.segment;
                if cursors[source] == segment.terms.len() {
                    continue;
                }
                let candidate = segment.terms.get(cursors[source]);
                match term.map_or(Ordering::Less, |term| candidate.cmp(term)) {
                    Ordering::Less => {
                        term = Some(candidate);
                        lowest.clear();
                        lowest.push(source);
                    }
                    Ordering::Equal => lowest.push(source),
                    Ordering::Greater => {}
                }
            }
            let Some(term) = term else {
                break;
            };
            for source in &lowest {
                for list in sources[*source].segment.postings.lists(cursors[*source]) {
                    for (posting, positions) in list.with_positions() {
                        match renumbered[*source].get(posting.note as usize) {
                            None | Some(&GONE) => {}
                            Some(&note) => writer.lists[list.field]
                                .push(Posting { note, ..posting }, positions),
                        }
                    }
                }
                cursors[*source] += 1;
            }
            writer.finish_term(term);
        }
        writer.finish(notes, lengths)
    }
}
