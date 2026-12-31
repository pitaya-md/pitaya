use std::{
    collections::BTreeMap,
    mem,
    ops::Range,
    sync::{Arc, Mutex, PoisonError},
};

use merge::text_edits;
use yrs::{
    Assoc, ClientID, Doc, GetString, IndexedSequence, Observable, OffsetKind, Options, Out,
    ReadTxn, StateVector, StickyIndex, Text, TextRef, Transact, TransactionMut, Update,
    branch::{Branch, BranchPtr},
    types::Delta,
    updates::{decoder::Decode, encoder::Encode},
};

use crate::{MalformedUpdate, parts::body_start};

const FRONTMATTER: &str = "frontmatter";
const BODY: &str = "body";

/// A change from another person. Several of them are in order, do not overlap, and all have places
/// in the text from before the first one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// What a change from another person did.
#[derive(Debug, Default)]
pub struct Applied {
    /// What became different here, also when only a part could be read.
    pub edits: Vec<Edit>,
    /// The lines from before that were changed or deleted, and how often the text had each one.
    pub gone: Vec<(String, usize)>,
    pub problem: Option<MalformedUpdate>,
}

/// The text of a note, and how everyone who edits it agrees on it. Changes that people make at the
/// same time end in the same text for all of them.
pub struct SharedNote {
    doc: Doc,
    frontmatter: TextRef,
    body: TextRef,
    text: String,
    body_start: usize,
}

impl Default for SharedNote {
    fn default() -> Self {
        // Clients of 32 bits, like those of the other apps.
        Self::with_client(ClientID::random().get() & u64::from(u32::MAX))
    }
}

impl SharedNote {
    pub(crate) fn with_client(client: u64) -> Self {
        let mut options = Options::with_client_id(ClientID::new(client));
        options.offset_kind = OffsetKind::Bytes;
        let doc = Doc::with_options(options);
        let frontmatter = doc.get_or_insert_text(FRONTMATTER);
        let body = doc.get_or_insert_text(BODY);
        Self {
            doc,
            frontmatter,
            body,
            text: String::new(),
            body_start: 0,
        }
    }

    pub fn client(&self) -> u64 {
        self.doc.client_id().get()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether nobody ever wrote in it, which is not the same as a text without letters.
    pub fn is_new(&self) -> bool {
        self.doc.transact().state_vector().is_empty()
    }

    /// Whether both can come from the same first text. A new note goes with every other.
    pub(crate) fn shares_history_with(&self, other: &Self) -> bool {
        let (here, there) = (self.state_vector(), other.state_vector());
        let is_known = |client: &ClientID| here.contains_client(client);
        here.is_empty() || there.is_empty() || there.iter().any(|(client, _)| is_known(client))
    }

    /// Gives a new note its first text. Everyone who starts from the same text makes the same
    /// history, so two people who open a note at once do not get its text twice.
    pub(crate) fn seed(&mut self, text: &str) -> Applied {
        let (frontmatter, body) = text.split_at(body_start(text));
        let units = frontmatter.encode_utf16().chain([0]);
        let client = hash(units.chain(body.encode_utf16()));
        let seed = Self::with_client(u64::from(client));
        let mut change = seed.doc.transact_mut();
        for (part, text) in [(&seed.frontmatter, frontmatter), (&seed.body, body)] {
            if !text.is_empty() {
                part.insert(&mut change, 0, text);
            }
        }
        drop(change);
        self.apply(&seed.state_since(&StateVector::default()))
    }

    /// Changes the text here, and returns what the others need to do the same.
    pub fn edit(&mut self, range: Range<usize>, insert: &str) -> Vec<u8> {
        let mut next = String::with_capacity(self.text.len() + insert.len());
        next.push_str(&self.text[..range.start]);
        next.push_str(insert);
        next.push_str(&self.text[range.end..]);
        let next_start = body_start(&next);
        let is_body = range.start >= self.body_start && next_start == self.body_start;
        let grown = (self.body_start + insert.len()).checked_sub(range.len());
        let is_frontmatter = range.end <= self.body_start && Some(next_start) == grown;
        if !is_body && !is_frontmatter {
            return self.replace(&next);
        }
        let mut change = self.doc.transact_mut();
        let (part, start) = if is_body {
            (&self.body, self.body_start)
        } else {
            (&self.frontmatter, 0)
        };
        splice(
            part,
            &mut change,
            range.start - start..range.end - start,
            insert,
        );
        change.commit();
        let update = change.encode_update_v1();
        drop(change);
        self.text = next;
        self.body_start = next_start;
        update
    }

    /// Makes several changes in one walk over the text. They are in order, do not overlap, and all
    /// have places in the text from before the first one. `None` when they do not fit the text.
    pub fn edit_all(&mut self, edits: Vec<Edit>) -> Option<Vec<u8>> {
        if let [Edit { range, text }] = &edits[..] {
            return Some(self.edit(range.clone(), text));
        }
        let next = with_edits(&self.text, &edits)?;
        let start = self.body_start;
        let is_body = edits.iter().all(|edit| edit.range.start >= start);
        if !is_body || body_start(&next) != start {
            return Some(self.replace(&next));
        }
        let in_body = edits.into_iter().map(|Edit { range, text }| Edit {
            range: range.start - start..range.end - start,
            text,
        });
        let mut change = self.doc.transact_mut();
        self.body.apply_delta(&mut change, deltas(in_body));
        change.commit();
        let update = change.encode_update_v1();
        drop(change);
        self.text = next;
        Some(update)
    }

    /// Makes the text the given one. Only the words and lines that differ change, because others can
    /// change the rest at the same moment.
    pub fn replace(&mut self, next: &str) -> Vec<u8> {
        let next_start = body_start(next);
        let mut change = self.doc.transact_mut();
        let parts = [
            (
                &self.frontmatter,
                self.text[..self.body_start].to_owned(),
                &next[..next_start],
            ),
            (
                &self.body,
                self.text[self.body_start..].to_owned(),
                &next[next_start..],
            ),
        ];
        for (part, current, next) in parts {
            part.apply_delta(&mut change, deltas(differences(&current, next)));
        }
        change.commit();
        let update = change.encode_update_v1();
        drop(change);
        next.clone_into(&mut self.text);
        self.body_start = next_start;
        update
    }

    /// Takes the changes of the others in, as far as they can be read.
    pub fn apply(&mut self, update: &[u8]) -> Applied {
        let update = match Update::decode_v1(update) {
            Ok(update) => update,
            Err(error) => {
                return Applied {
                    problem: Some(MalformedUpdate(error.to_string())),
                    ..Applied::default()
                };
            }
        };
        let deltas: [Arc<Mutex<Vec<Delta>>>; 2] = Default::default();
        for (part, deltas) in [&self.frontmatter, &self.body].into_iter().zip(&deltas) {
            let deltas = deltas.clone();
            part.observe("edits", move |change, event| {
                let mut deltas = deltas.lock().unwrap_or_else(PoisonError::into_inner);
                deltas.extend_from_slice(event.delta(change));
            });
        }
        let mut change = self.doc.transact_mut();
        let applied = change.apply_update(update);
        drop(change);
        self.frontmatter.unobserve("edits");
        self.body.unobserve("edits");

        let read = self.doc.transact();
        let mut next = self.frontmatter.get_string(&read);
        let next_start = next.len();
        next.push_str(&self.body.get_string(&read));
        drop(read);
        let [frontmatter, body] = deltas
            .map(|deltas| mem::take(&mut *deltas.lock().unwrap_or_else(PoisonError::into_inner)));
        let mut edits = Vec::new();
        let is_known = add_edits(&mut edits, 0, frontmatter)
            && add_edits(&mut edits, self.body_start, body)
            && with_edits(&self.text, &edits).as_deref() == Some(&*next);
        if !is_known {
            edits = differences(&self.text, &next);
        }
        let gone = changed_lines(&self.text, &edits);
        self.text = next;
        self.body_start = next_start;
        Applied {
            edits,
            gone,
            problem: (applied.err()).map(|error| MalformedUpdate(error.to_string())),
        }
    }

    /// Everything that is not in `known`.
    pub(crate) fn state_since(&self, known: &StateVector) -> Vec<u8> {
        self.doc.transact().encode_state_as_update_v1(known)
    }

    pub(crate) fn state_vector(&self) -> StateVector {
        self.doc.transact().state_vector()
    }

    pub(crate) fn encoded_state_vector(&self) -> Vec<u8> {
        self.state_vector().encode_v1()
    }

    /// Marks a place that stays between the same letters while people write.
    pub(crate) fn mark(&self, offset: usize) -> Option<StickyIndex> {
        let (part, offset) = match offset.checked_sub(self.body_start) {
            Some(offset) => (&self.body, offset),
            None => (&self.frontmatter, offset),
        };
        let read = self.doc.transact();
        part.sticky_index(&read, u32::try_from(offset).ok()?, Assoc::After)
    }

    pub(crate) fn place(&self, mark: &StickyIndex) -> Option<usize> {
        let read = self.doc.transact();
        let place = mark.get_offset(&read)?;
        let is_body = place.branch == BranchPtr::from(AsRef::<Branch>::as_ref(&self.body));
        let start = if is_body { self.body_start } else { 0 };
        let offset = start + usize::try_from(place.index).ok()?;
        self.text.is_char_boundary(offset).then_some(offset)
    }
}

fn splice(part: &TextRef, change: &mut TransactionMut, range: Range<usize>, insert: &str) {
    let (start, removed) = (offset(range.start), offset(range.len()));
    if removed > 0 {
        part.remove_range(change, start, removed);
    }
    if !insert.is_empty() {
        part.insert(change, start, insert);
    }
}

fn offset(bytes: usize) -> u32 {
    u32::try_from(bytes).unwrap_or(u32::MAX)
}

/// The changes that turn a text into another, in order.
pub(crate) fn differences(current: &str, next: &str) -> Vec<Edit> {
    let edits = text_edits(current, next).into_iter();
    edits.map(|(range, text)| Edit { range, text }).collect()
}

/// One walk over the text for all edits. Each edit alone would look for its place from the start.
fn deltas(edits: impl IntoIterator<Item = Edit>) -> impl Iterator<Item = Delta<String>> {
    let mut at = 0;
    edits.into_iter().flat_map(move |Edit { range, text }| {
        let kept = offset(range.start - at);
        at = range.end;
        [
            (kept > 0).then_some(Delta::Retain(kept, None)),
            (!text.is_empty()).then_some(Delta::Inserted(text, None)),
            (!range.is_empty()).then(|| Delta::Deleted(offset(range.len()))),
        ]
        .into_iter()
        .flatten()
    })
}

/// Adds the changes of one part, which starts at `start`. It fails on what is no text.
fn add_edits(edits: &mut Vec<Edit>, start: usize, deltas: Vec<Delta>) -> bool {
    let mut at = start;
    let mut open: Option<Edit> = None;
    for delta in deltas {
        match delta {
            Delta::Retain(length, _) => {
                edits.extend(open.take());
                at += length as usize;
            }
            Delta::Deleted(length) => {
                let edit = open.get_or_insert_with(|| Edit {
                    range: at..at,
                    text: String::new(),
                });
                at += length as usize;
                edit.range.end = at;
            }
            Delta::Inserted(Out::Any(yrs::Any::String(text)), _) => {
                let edit = open.get_or_insert_with(|| Edit {
                    range: at..at,
                    text: String::new(),
                });
                edit.text.push_str(&text);
            }
            Delta::Inserted(..) => return false,
        }
    }
    edits.extend(open);
    true
}

/// The lines of `text` from which something was deleted, and how often the text has each one.
fn changed_lines(text: &str, edits: &[Edit]) -> Vec<(String, usize)> {
    let mut changed = BTreeMap::new();
    for range in edits.iter().map(|edit| &edit.range) {
        if !range.is_empty() {
            let start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
            let end = text[range.end..].find('\n');
            let end = end.map_or(text.len(), |length| range.end + length);
            changed.extend(text[start..end].lines().map(|line| (line, 0)));
        }
    }
    for line in text.lines() {
        if let Some(copies) = changed.get_mut(line) {
            *copies += 1;
        }
    }
    changed
        .into_iter()
        .map(|(line, copies)| (line.to_owned(), copies))
        .collect()
}

pub(crate) fn with_edits(text: &str, edits: &[Edit]) -> Option<String> {
    let mut result = String::with_capacity(text.len());
    let mut at = 0;
    for edit in edits {
        result.push_str(text.get(at..edit.range.start)?);
        result.push_str(&edit.text);
        at = edit.range.end;
    }
    result.push_str(text.get(at..)?);
    Some(result)
}

pub(crate) fn hash(units: impl IntoIterator<Item = u16>) -> u32 {
    units.into_iter().fold(0x811c_9dc5, |hash, unit| {
        (hash ^ u32::from(unit)).wrapping_mul(0x0100_0193)
    })
}
