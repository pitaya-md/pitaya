use std::{cmp::Ordering, sync::Arc};

use crate::{
    cancel::{CancelToken, Cancelled},
    document::Note,
    phrase::scan_phrase,
    query::{Clause, Query},
    segment::{FIELDS, FieldLengths, PostingList, Segment, SegmentView},
};

/// Title, aliases, tags, properties, body.
const FIELD_WEIGHTS: [f32; FIELDS] = [3.0, 2.0, 2.0, 1.0, 1.0];
const TERM_SATURATION: f32 = 1.2;
const LENGTH_NORMALIZATION: f32 = 0.7;

/// The index at one point in time. Cloning it is cheap, and later updates never change it.
#[derive(Clone, Debug, Default)]
pub struct Snapshot(Arc<SnapshotState>);

#[derive(Debug, Default)]
struct SnapshotState {
    segments: Vec<SegmentView>,
    totals: Totals,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Totals {
    pub notes: usize,
    pub lengths: [u64; FIELDS],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub note: Arc<Note>,
    pub score: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchResults {
    pub hits: Vec<Hit>,
    /// How many notes matched, including those past the limit.
    pub total: usize,
}

impl Totals {
    pub fn add(&mut self, lengths: &FieldLengths) {
        self.notes += 1;
        for (total, length) in self.lengths.iter_mut().zip(lengths) {
            *total += u64::from(*length);
        }
    }

    pub fn subtract(&mut self, lengths: &FieldLengths) {
        self.notes -= 1;
        for (total, length) in self.lengths.iter_mut().zip(lengths) {
            *total -= u64::from(*length);
        }
    }
}

impl Snapshot {
    pub(crate) fn new(segments: Vec<SegmentView>, totals: Totals) -> Self {
        Self(Arc::new(SnapshotState { segments, totals }))
    }

    pub(crate) fn segments(&self) -> &[SegmentView] {
        &self.0.segments
    }

    pub fn len(&self) -> usize {
        self.0.totals.notes
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn notes(&self) -> impl Iterator<Item = &Arc<Note>> {
        let segments = self.segments().iter();
        segments.flat_map(|view| {
            let notes = view.segment.notes.iter().zip(0..);
            let notes = notes.filter(|(_, index)| view.is_live(*index));
            notes.map(|(note, _)| note)
        })
    }

    /// How many notes have the word, spelled as [`for_each_word`](crate::for_each_word) gives it.
    pub fn count(&self, word: &str) -> usize {
        let in_segment = |view: &SegmentView| {
            let segment = &view.segment;
            let term = segment.terms.find(word)?;
            let mut notes: Vec<u32> = segment
                .postings
                .lists(term)
                .flat_map(|list| list.postings())
                .map(|posting| posting.note)
                .filter(|note| view.is_live(*note))
                .collect();
            notes.sort_unstable();
            notes.dedup();
            Some(notes.len())
        };
        self.segments().iter().filter_map(in_segment).sum()
    }

    /// Runs on the calling thread, so call it from a background one and cancel it on new input.
    pub fn search(
        &self,
        query: &Query,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<SearchResults, Cancelled> {
        self.search_among(query, limit, cancel, |_| true)
    }

    /// Finds the first notes in the order of `compare`. The score only decides between equal ones.
    pub fn search_sorted(
        &self,
        query: &Query,
        limit: usize,
        cancel: &CancelToken,
        compare: impl Fn(&Note, &Note) -> Ordering,
    ) -> Result<SearchResults, Cancelled> {
        self.search_query(query, limit, cancel, |_| true, compare)
    }

    /// Searches only the notes that `accept` lets through. The others take no place in the limit
    /// or the total.
    pub fn search_among(
        &self,
        query: &Query,
        limit: usize,
        cancel: &CancelToken,
        accept: impl Fn(&Note) -> bool,
    ) -> Result<SearchResults, Cancelled> {
        self.search_query(query, limit, cancel, accept, |_, _| Ordering::Equal)
    }

    fn search_query(
        &self,
        query: &Query,
        limit: usize,
        cancel: &CancelToken,
        accept: impl Fn(&Note) -> bool,
        compare: impl Fn(&Note, &Note) -> Ordering,
    ) -> Result<SearchResults, Cancelled> {
        match query.is_empty() {
            true => Ok(SearchResults::default()),
            false => self.search_with(query, limit, cancel, accept, compare),
        }
    }

    /// An empty query has every note.
    pub(crate) fn search_with(
        &self,
        query: &Query,
        limit: usize,
        cancel: &CancelToken,
        accept: impl Fn(&Note) -> bool,
        compare: impl Fn(&Note, &Note) -> Ordering,
    ) -> Result<SearchResults, Cancelled> {
        cancel.check()?;
        let scores = self.score(&query.clauses, cancel)?;
        let mut matched = Vec::new();
        for (view, scores) in self.0.segments.iter().zip(&scores) {
            cancel.check()?;
            for (index, (note, score)) in view.segment.notes.iter().zip(scores).enumerate() {
                let is_match = query.clauses.is_empty() || *score > 0.0;
                if is_match
                    && view.is_live(index as u32)
                    && query.filters.accept(note)
                    && accept(note)
                {
                    matched.push((*score, note));
                }
            }
        }
        let total = matched.len();
        let in_order = |left: &(f32, &Arc<Note>), right: &(f32, &Arc<Note>)| {
            compare(left.1, right.1)
                .then_with(|| right.0.total_cmp(&left.0))
                .then_with(|| right.1.modified.cmp(&left.1.modified))
                .then_with(|| left.1.id.cmp(&right.1.id))
        };
        if limit < total {
            matched.select_nth_unstable_by(limit, &in_order);
            matched.truncate(limit);
        }
        matched.sort_unstable_by(in_order);
        let hits = matched
            .into_iter()
            .map(|(score, note)| Hit {
                note: Arc::clone(note),
                score,
            })
            .collect();
        Ok(SearchResults { hits, total })
    }

    /// BM25F: a clause counts once for each note, however many terms and fields answer it, so a
    /// rare term reached through a prefix or a typo cannot outrank the typed word by being rare.
    fn score(&self, clauses: &[Clause], cancel: &CancelToken) -> Result<Vec<Vec<f32>>, Cancelled> {
        let state = &*self.0;
        let zeroed = || -> Vec<Vec<f32>> {
            let segments = state.segments.iter();
            segments
                .map(|view| vec![0.0; view.segment.notes.len()])
                .collect()
        };
        let norms = LengthNorms::new(&state.totals);
        let mut scores = zeroed();
        let mut frequencies = zeroed();
        for clause in clauses {
            for (view, frequencies) in state.segments.iter().zip(&mut frequencies) {
                frequencies.fill(0.0);
                let mut sink = FrequencySink {
                    lengths: &view.segment.lengths,
                    norms: &norms,
                    frequencies,
                };
                if clause.leading.is_empty() {
                    scan_term(&view.segment, clause, &mut sink, cancel)?;
                } else {
                    scan_phrase(&view.segment, clause, &mut sink, cancel)?;
                }
            }
            let rarity = clause.weight.unwrap_or_else(|| {
                let matching = state
                    .segments
                    .iter()
                    .zip(&frequencies)
                    .flat_map(|(view, frequencies)| {
                        frequencies.iter().enumerate().filter(|(note, frequency)| {
                            **frequency > 0.0 && view.is_live(*note as u32)
                        })
                    })
                    .count();
                rarity(state.totals.notes, matching)
            });
            for (scores, frequencies) in scores.iter_mut().zip(&frequencies) {
                for (score, frequency) in scores.iter_mut().zip(frequencies) {
                    if *frequency > 0.0 {
                        *score += rarity * frequency / (TERM_SATURATION + frequency);
                    } else if clause.required {
                        *score = f32::NEG_INFINITY;
                    }
                }
            }
        }
        Ok(scores)
    }
}

fn rarity(notes: usize, matching: usize) -> f32 {
    let (notes, matching) = (notes as f32, matching as f32);
    (1.0 + (notes - matching + 0.5) / (matching + 0.5)).ln()
}

/// Takes what a scan finds.
pub(crate) trait PostingSink {
    fn add(&mut self, field: usize, note: u32, count: u32, weight: f32);

    fn add_list(&mut self, list: &PostingList<'_>, weight: f32) {
        for posting in list.postings() {
            self.add(list.field, posting.note, posting.count, weight);
        }
    }
}

pub(crate) fn scan_term(
    segment: &Segment,
    clause: &Clause,
    sink: &mut impl PostingSink,
    cancel: &CancelToken,
) -> Result<(), Cancelled> {
    let mut pattern = clause.last_pattern();
    segment.terms.for_each_match(&mut pattern, |found| {
        cancel.check()?;
        if let Some((term, score)) = found {
            for list in segment.postings.lists(term) {
                sink.add_list(&list, score.weight());
            }
        }
        Ok(())
    })
}

struct LengthNorms([f32; FIELDS]);

impl LengthNorms {
    fn new(totals: &Totals) -> Self {
        Self(totals.lengths.map(|total| {
            if total == 0 {
                0.0
            } else {
                LENGTH_NORMALIZATION * totals.notes as f32 / total as f32
            }
        }))
    }
}

struct FrequencySink<'a> {
    lengths: &'a [FieldLengths],
    norms: &'a LengthNorms,
    frequencies: &'a mut [f32],
}

impl PostingSink for FrequencySink<'_> {
    #[inline]
    fn add(&mut self, field: usize, note: u32, count: u32, weight: f32) {
        let note = note as usize;
        let (Some(lengths), Some(frequency)) =
            (self.lengths.get(note), self.frequencies.get_mut(note))
        else {
            return;
        };
        let norm = 1.0 - LENGTH_NORMALIZATION + self.norms.0[field] * lengths[field] as f32;
        *frequency += weight * FIELD_WEIGHTS[field] * count as f32 / norm;
    }
}
