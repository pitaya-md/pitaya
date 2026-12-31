use crate::{
    cancel::{CancelToken, Cancelled},
    query::Clause,
    segment::{FIELDS, Posting, PostingList, Segment, decode_positions},
    snapshot::FrequencySink,
};

pub(crate) fn scan_phrase(
    segment: &Segment,
    clause: &Clause,
    sink: &mut FrequencySink<'_>,
    cancel: &CancelToken,
) -> Result<(), Cancelled> {
    let mut leading = Vec::with_capacity(clause.leading.len());
    for term in &clause.leading {
        match segment.terms.find(term) {
            Some(term) => leading.push(term),
            None => return Ok(()),
        }
    }
    let mut last = Vec::new();
    segment
        .terms
        .for_each_match(&mut clause.last_pattern(), |found| {
            last.extend(found.map(|(term, _)| term));
            cancel.check()
        })?;
    for field in 0..FIELDS {
        let list_of = |term: usize| {
            let mut lists = segment.postings.lists(term);
            lists.find(|list| list.field == field)
        };
        let Some(lists) = leading
            .iter()
            .map(|term| list_of(*term))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        let starts = note_starts(segment, field);
        let mut ends: Option<Places<'_>> = None;
        for list in &lists {
            cancel.check()?;
            ends = Some(Places::reached(&starts, list, ends.as_ref()));
        }
        let Some(ends) = ends else {
            continue;
        };
        for term in &last {
            cancel.check()?;
            let Some(list) = list_of(*term) else {
                continue;
            };
            for (posting, positions) in list.with_positions() {
                let count = ends.continued(posting, positions).count();
                if count > 0 {
                    sink.add(field, posting.note, count as u32, 1.0);
                }
            }
        }
    }
    Ok(())
}

/// Every position in one field of a segment has its own bit. Those of note `n` begin at
/// `starts[n]`.
struct Places<'a> {
    starts: &'a [usize],
    bits: Vec<u64>,
    /// Notes with any bit set. Most postings miss, and this avoids decoding their positions.
    notes: Vec<bool>,
}

fn note_starts(segment: &Segment, field: usize) -> Vec<usize> {
    let mut total = 0;
    let mut starts = Vec::with_capacity(segment.lengths.len() + 1);
    starts.push(0);
    starts.extend(segment.lengths.iter().map(|lengths| {
        total += lengths[field] as usize;
        total
    }));
    starts
}

impl<'a> Places<'a> {
    /// The positions of a term, or only those right after a place in `before`.
    fn reached(starts: &'a [usize], list: &PostingList<'_>, before: Option<&Self>) -> Self {
        let total = starts.last().copied().unwrap_or(0);
        let mut places = Self {
            starts,
            bits: vec![0; total.div_ceil(64)],
            notes: vec![false; starts.len()],
        };
        for (posting, positions) in list.with_positions() {
            match before {
                None => {
                    decode_positions(positions).for_each(|place| places.set(posting.note, place));
                }
                Some(before) => before
                    .continued(posting, positions)
                    .for_each(|place| places.set(posting.note, place)),
            }
        }
        places
    }

    fn continued(&self, posting: Posting, positions: &[u8]) -> impl Iterator<Item = u32> {
        let note = posting.note as usize;
        let start = self.starts.get(note).copied();
        let is_reached = self.notes.get(note).copied().unwrap_or(false);
        let positions = if is_reached { positions } else { &[] };
        decode_positions(positions).filter(move |position| {
            let bit = position
                .checked_sub(1)
                .and_then(|before| Some(start? + before as usize));
            bit.is_some_and(|bit| {
                let word = self.bits.get(bit / 64).copied().unwrap_or(0);
                word & (1 << (bit % 64)) != 0
            })
        })
    }

    fn set(&mut self, note: u32, position: u32) {
        let Some(start) = self.starts.get(note as usize) else {
            return;
        };
        let bit = start + position as usize;
        if let Some(word) = self.bits.get_mut(bit / 64) {
            *word |= 1 << (bit % 64);
            self.notes[note as usize] = true;
        }
    }
}
