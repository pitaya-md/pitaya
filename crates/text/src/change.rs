use crate::snapshot::Snapshot;
use language::tr;
use std::{ops::Range, sync::Arc};

/// Which neighbour a position belongs to when text is inserted exactly there, or when the position
/// can be drawn in two places (a soft wrap, a change of writing direction).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Bias {
    #[default]
    Left,
    Right,
}

/// Replaces the bytes in `range` of the text before the change with `text`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub text: Arc<str>,
}

impl Edit {
    fn grows_by(&self) -> isize {
        self.text.len() as isize - self.range.len() as isize
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error("range {range:?} is outside a text of {len} bytes")]
    OutOfBounds { range: Range<usize>, len: usize },
    #[error("range {0:?} does not start and end on character boundaries")]
    NotCharBoundary(Range<usize>),
    #[error("ranges {0:?} and {1:?} overlap")]
    Overlap(Range<usize>, Range<usize>),
    #[error("the change was made for a text of {expected} bytes, but the text has {actual}")]
    WrongBase { expected: usize, actual: usize },
    #[error("{}", tr!("the text is read-only"))]
    ReadOnly,
}

/// An atomic set of edits. The edits are sorted, do not overlap, and all refer to the text before
/// the change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeSet {
    edits: Arc<[Edit]>,
    /// How far each edit moves the text after it, together with the edits before it.
    shifts: Arc<[isize]>,
    base_len: usize,
}

impl ChangeSet {
    fn from_sorted(edits: impl Into<Arc<[Edit]>>, base_len: usize) -> Self {
        let edits = edits.into();
        let shifts = edits.iter().scan(0, |shift, edit| {
            *shift += edit.grows_by();
            Some(*shift)
        });
        Self {
            shifts: shifts.collect(),
            edits,
            base_len,
        }
    }

    pub fn new<I, T>(base: &Snapshot, edits: I) -> Result<Self, EditError>
    where
        I: IntoIterator<Item = (Range<usize>, T)>,
        T: Into<Arc<str>>,
    {
        let mut edits = edits
            .into_iter()
            .map(|(range, text)| Edit {
                range,
                text: text.into(),
            })
            .filter(|edit| !edit.range.is_empty() || !edit.text.is_empty())
            .collect::<Vec<_>>();
        edits.sort_by_key(|edit| (edit.range.start, edit.range.end));
        for edit in &edits {
            base.check_range(&edit.range)?;
        }
        for pair in edits.windows(2) {
            let (previous, next) = (&pair[0].range, &pair[1].range);
            if previous.end > next.start || previous == next {
                return Err(EditError::Overlap(previous.clone(), next.clone()));
            }
        }
        Ok(Self::from_sorted(edits, base.len()))
    }

    pub(crate) fn empty(base_len: usize) -> Self {
        Self::from_sorted([], base_len)
    }

    pub(crate) fn replace_all(base_len: usize, text: impl Into<Arc<str>>) -> Self {
        let edit = Edit {
            range: 0..base_len,
            text: text.into(),
        };
        Self::from_sorted([edit], base_len)
    }

    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }

    /// The length of the text this change applies to.
    pub fn base_len(&self) -> usize {
        self.base_len
    }

    pub fn new_len(&self) -> usize {
        self.base_len
            .saturating_add_signed(self.shift_before(self.edits.len()))
    }

    /// The ranges the inserted texts occupy after the change, one per edit.
    pub fn new_ranges(&self) -> impl Iterator<Item = Range<usize>> + '_ {
        self.edits.iter().scan(0isize, |shift, edit| {
            let start = edit.range.start.saturating_add_signed(*shift);
            *shift += edit.grows_by();
            Some(start..start + edit.text.len())
        })
    }

    /// Where `offset` is after the change. `bias` decides which side of an insertion at exactly
    /// `offset`, or of a replacement around it, the result falls on.
    pub fn map_offset(&self, offset: usize, bias: Bias) -> usize {
        let index = self.first_ending_from(offset);
        let shift = self.shift_before(index);
        let edit = match self.edits.get(index) {
            Some(edit) if edit.range.start <= offset => edit,
            _ => return offset.saturating_add_signed(shift),
        };
        let start = edit.range.start.saturating_add_signed(shift);
        let side = if edit.range.is_empty() {
            bias
        } else if offset == edit.range.start {
            Bias::Left
        } else if offset == edit.range.end {
            Bias::Right
        } else {
            bias
        };
        match side {
            Bias::Left => start,
            Bias::Right => start + edit.text.len(),
        }
    }

    /// The index of the first edit that ends at `offset` or later.
    fn first_ending_from(&self, offset: usize) -> usize {
        self.edits.partition_point(|edit| edit.range.end < offset)
    }

    /// How far the edits before the one at `index` move the text after them.
    fn shift_before(&self, index: usize) -> isize {
        index.checked_sub(1).map_or(0, |last| self.shifts[last])
    }

    /// Whether an edit replaces the text right before `offset`.
    pub fn joins_at(&self, offset: usize) -> bool {
        self.edits
            .get(self.first_ending_from(offset))
            .is_some_and(|edit| edit.range.start < offset)
    }

    /// Whether an edit replaces the text on both sides of `offset`.
    pub fn surrounds(&self, offset: usize) -> bool {
        self.edits
            .get(self.first_ending_from(offset + 1))
            .is_some_and(|edit| edit.range.start < offset)
    }

    /// Whether an edit changes what is inside `range`. An edit next to it does not count.
    pub fn changes_inside(&self, range: &Range<usize>) -> bool {
        self.edits
            .get(self.first_ending_from(range.start + 1))
            .is_some_and(|edit| edit.range.start < range.end)
    }

    /// The change that restores `base` after this change was applied to it.
    pub fn invert(&self, base: &Snapshot) -> Self {
        let edits = self
            .new_ranges()
            .zip(self.edits.iter())
            .map(|(range, edit)| Edit {
                range,
                text: base.slice(edit.range.clone()).into(),
            })
            .collect::<Vec<_>>();
        Self::from_sorted(edits, self.new_len())
    }

    /// The single change equal to applying `self` and then `next`.
    pub fn compose(&self, next: &ChangeSet) -> Self {
        debug_assert_eq!(self.new_len(), next.base_len);
        let mut first = Operations::new(&self.edits);
        let mut second = Operations::new(&next.edits);
        let mut composed = ChangeBuilder::default();
        loop {
            match (first.current, second.current) {
                (Operation::Delete(len), _) => {
                    composed.delete(len);
                    first.advance(len);
                }
                (_, Operation::Insert(text)) => {
                    composed.insert(text);
                    second.advance(text.len());
                }
                (Operation::Insert(text), Operation::Retain(len)) => {
                    let len = len.min(text.len());
                    composed.insert(&text[..len]);
                    first.advance(len);
                    second.advance(len);
                }
                (Operation::Insert(text), Operation::Delete(len)) => {
                    let len = len.min(text.len());
                    first.advance(len);
                    second.advance(len);
                }
                (Operation::Retain(len), Operation::Delete(deleted)) => {
                    let len = len.min(deleted);
                    composed.delete(len);
                    first.advance(len);
                    second.advance(len);
                }
                (Operation::Retain(first_len), Operation::Retain(second_len)) => {
                    let len = first_len.min(second_len);
                    if len == Operation::REST {
                        break;
                    }
                    composed.retain(len);
                    first.advance(len);
                    second.advance(len);
                }
            }
        }
        Self::from_sorted(composed.finish(), self.base_len)
    }

    /// The same change for a text that `other` has changed first. Both refer to the same text. What
    /// `other` inserted stays, and what both delete is deleted once. Where both insert at one
    /// place, the text of the change that goes first is on the left, so exactly one of the two may.
    pub(crate) fn after(&self, other: &ChangeSet, goes_first: bool) -> Self {
        debug_assert_eq!(self.base_len, other.base_len);
        let mut own = Operations::new(&self.edits);
        let mut done = Operations::new(&other.edits);
        let mut changes = ChangeBuilder::default();
        loop {
            match (own.current, done.current) {
                (Operation::Insert(text), theirs)
                    if goes_first || !matches!(theirs, Operation::Insert(_)) =>
                {
                    changes.insert(text);
                    own.advance(text.len());
                }
                (_, Operation::Insert(text)) => {
                    changes.retain(text.len());
                    done.advance(text.len());
                }
                (Operation::Insert(_), _) => unreachable!("the first case takes it"),
                (
                    Operation::Retain(own_len) | Operation::Delete(own_len),
                    Operation::Retain(done_len) | Operation::Delete(done_len),
                ) => {
                    let len = own_len.min(done_len);
                    if len == Operation::REST {
                        break;
                    }
                    if matches!(done.current, Operation::Retain(_)) {
                        match own.current {
                            Operation::Delete(_) => changes.delete(len),
                            _ => changes.retain(len),
                        }
                    }
                    own.advance(len);
                    done.advance(len);
                }
            }
        }
        Self::from_sorted(changes.finish(), other.new_len())
    }
}

#[derive(Clone, Copy)]
enum Operation<'a> {
    Retain(usize),
    Delete(usize),
    Insert(&'a str),
}

impl Operation<'_> {
    const REST: usize = usize::MAX;
}

struct Operations<'a> {
    edits: std::slice::Iter<'a, Edit>,
    pending_insert: Option<&'a str>,
    position: usize,
    upcoming: Option<&'a Edit>,
    current: Operation<'a>,
}

impl<'a> Operations<'a> {
    fn new(edits: &'a [Edit]) -> Self {
        let mut operations = Self {
            edits: edits.iter(),
            pending_insert: None,
            position: 0,
            upcoming: None,
            current: Operation::Retain(0),
        };
        operations.upcoming = operations.edits.next();
        operations.load();
        operations
    }

    fn load(&mut self) {
        self.current = loop {
            if let Some(text) = self.pending_insert.take() {
                if text.is_empty() {
                    continue;
                }
                break Operation::Insert(text);
            }
            let Some(edit) = self.upcoming else {
                break Operation::Retain(Operation::REST);
            };
            if self.position < edit.range.start {
                let len = edit.range.start - self.position;
                self.position = edit.range.start;
                break Operation::Retain(len);
            }
            self.upcoming = self.edits.next();
            self.position = edit.range.end;
            self.pending_insert = Some(&edit.text);
            if !edit.range.is_empty() {
                break Operation::Delete(edit.range.len());
            }
        };
    }

    fn advance(&mut self, by: usize) {
        let rest = match self.current {
            Operation::Retain(Operation::REST) => return,
            Operation::Retain(len) => Operation::Retain(len - by),
            Operation::Delete(len) => Operation::Delete(len - by),
            Operation::Insert(text) => Operation::Insert(&text[by..]),
        };
        match rest {
            Operation::Retain(0) | Operation::Delete(0) | Operation::Insert("") => self.load(),
            rest => self.current = rest,
        }
    }
}

#[derive(Default)]
struct ChangeBuilder {
    edits: Vec<Edit>,
    position: usize,
    deleted: usize,
    inserted: String,
}

impl ChangeBuilder {
    fn retain(&mut self, len: usize) {
        self.flush();
        self.position += len;
    }

    fn delete(&mut self, len: usize) {
        self.deleted += len;
    }

    fn insert(&mut self, text: &str) {
        self.inserted.push_str(text);
    }

    fn flush(&mut self) {
        let start = self.position;
        self.position += self.deleted;
        if self.deleted > 0 || !self.inserted.is_empty() {
            self.edits.push(Edit {
                range: start..self.position,
                text: std::mem::take(&mut self.inserted).into(),
            });
        }
        self.deleted = 0;
    }

    fn finish(mut self) -> Arc<[Edit]> {
        self.flush();
        self.edits.into()
    }
}
