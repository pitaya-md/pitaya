use std::ops::Range;

use crate::{Bias, ChangeSet, Selection, Selections, Snapshot};

/// What may follow a caret where a pair is opened, besides blanks.
const BEFORE: &str = ")]}:;>.,!?|*_~=";
/// What a quote does not open after.
const ENDS: &str = ")]}.,!?…";

/// The characters that come in pairs at one place of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    /// Typing the first one adds the second one behind the caret, or puts both around the selected
    /// text. The two are the same for quotes.
    pub closing: &'static [(char, char)],
    /// Characters that are only put around selected text, one on each side.
    pub around: &'static [char],
}

impl Pairs {
    pub fn closer(self, typed: char) -> Option<char> {
        let mut closing = self.closing.iter();
        closing.find(|(open, _)| *open == typed).map(|pair| pair.1)
    }

    pub fn around(self, typed: char) -> Option<char> {
        let is_around = self.around.contains(&typed);
        self.closer(typed).or(is_around.then_some(typed))
    }

    pub fn is_closer(self, typed: char) -> bool {
        self.closing.iter().any(|(_, close)| *close == typed)
    }
}

/// The characters that a pair added and that nobody typed yet. Typing one there goes over it.
#[derive(Clone, Debug, Default)]
pub struct Closers(Vec<usize>);

impl Closers {
    pub fn follow(&mut self, changes: &ChangeSet) {
        self.0
            .retain(|closer| !changes.changes_inside(&(*closer..closer + 1)));
        for closer in &mut self.0 {
            *closer = changes.map_offset(*closer, Bias::Right);
        }
    }

    /// Forgets the ones on lines that every caret has left, so that typing one there means another.
    pub fn forget_left(&mut self, text: &Snapshot, selections: &Selections) {
        self.0.retain(|closer| {
            let row = text.row_at(*closer);
            let mut heads = selections.iter().map(|selection| selection.head);
            heads.any(|head| head <= *closer && text.row_at(head) == row)
        });
    }

    /// Takes over what a [`TypedPair`] added, once its edits are made.
    pub fn add(&mut self, pair: &TypedPair) {
        self.0.extend(&pair.added);
    }
}

/// Where a character is typed.
#[derive(Clone, Debug)]
pub struct PairTarget<'a> {
    pub selection: Selection,
    /// What the character takes the place of: the selection, or what an input method composed.
    pub range: Range<usize>,
    /// While an input method composes, the text that was selected before, which can be empty.
    pub composed_over: Option<&'a str>,
    pub pairs: Pairs,
}

/// What a character does that opens, closes or goes around something.
#[derive(Clone, Debug)]
pub struct TypedPair {
    /// In order.
    pub edits: Vec<(Range<usize>, String)>,
    /// After the edits.
    pub selections: Selections,
    added: Vec<usize>,
}

impl TypedPair {
    /// `None` when no pair plays a part, so that the character is typed as any other. `primary` says
    /// which of the targets has the primary selection.
    pub fn new<'a>(
        text: &Snapshot,
        typed: char,
        targets: impl IntoIterator<Item = PairTarget<'a>>,
        primary: usize,
        closers: &Closers,
    ) -> Option<Self> {
        let mut typing = Typing::default();
        for target in targets {
            typing.type_at(text, typed, target, closers);
        }
        if !typing.is_paired {
            return None;
        }
        let primary = typing.selections.swap_remove(primary);
        Some(Self {
            edits: typing.edits,
            selections: Selections::new(primary, typing.selections),
            added: typing.added,
        })
    }
}

/// The two characters around a caret when they are an empty pair, which one key deletes.
pub fn empty_pair_around(text: &Snapshot, caret: usize, pairs: Pairs) -> Option<Range<usize>> {
    let place = Place::new(text, &(caret..caret));
    let (open, close) = (place.before?, place.after?);
    let pair = caret - open.len_utf8()..caret + close.len_utf8();
    let around = Place::new(text, &pair);
    let is_run = open == close && (around.before == Some(open) || around.after == Some(open));
    (pairs.closer(open) == Some(close) && !is_run).then_some(pair)
}

/// Edits in order, and the selections after them.
#[derive(Default)]
struct Typing {
    edits: Vec<(Range<usize>, String)>,
    selections: Vec<Selection>,
    added: Vec<usize>,
    shift: isize,
    is_paired: bool,
}

impl Typing {
    fn type_at(&mut self, text: &Snapshot, typed: char, target: PairTarget, closers: &Closers) {
        let PairTarget {
            selection,
            range,
            composed_over,
            pairs,
        } = target;
        let is_selected = composed_over.is_none() && !selection.is_caret();
        if let Some(close) = pairs.around(typed) {
            if is_selected {
                self.put_around(selection, typed, close);
                self.is_paired = true;
                return;
            }
            if let Some(over) = composed_over.filter(|over| !over.is_empty()) {
                let start = self.replace(range, format!("{typed}{over}{close}")) + typed.len_utf8();
                self.selections
                    .push(Selection::new(start, start + over.len()));
                self.is_paired = true;
                return;
            }
        }
        let place = Place::new(text, &range);
        let is_in_pair = closers.0.contains(&range.end);
        let (range, inserted) = if is_selected {
            (range, typed.to_string())
        } else if pairs.is_closer(typed) && place.after == Some(typed) && is_in_pair {
            self.is_paired = true;
            (range.start..range.end + typed.len_utf8(), typed.into())
        } else if let Some(close) = pairs.closer(typed)
            && place.opens(typed, close, is_in_pair)
        {
            self.is_paired = true;
            let caret = self.replace(range, format!("{typed}{close}")) + typed.len_utf8();
            self.added.push(caret);
            self.selections.push(Selection::caret(caret));
            return;
        } else {
            (range, typed.into())
        };
        let caret = self.replace(range, inserted) + typed.len_utf8();
        self.selections
            .push(Selection::caret(caret).with_affinity(Bias::Left));
    }

    /// Replaces a range and returns where the new text starts.
    fn replace(&mut self, range: Range<usize>, text: String) -> usize {
        let start = range.start.saturating_add_signed(self.shift);
        self.shift += text.len() as isize - range.len() as isize;
        match self.edits.last_mut() {
            Some((last, before)) if *last == range => before.push_str(&text),
            _ => self.edits.push((range, text)),
        }
        start
    }

    fn put_around(&mut self, selection: Selection, open: char, close: char) {
        let range = selection.range();
        let start = self.replace(range.start..range.start, open.into()) + open.len_utf8();
        self.replace(range.end..range.end, close.into());
        let inner = start..start + range.len();
        self.selections.push(selection.with_range(inner));
    }
}

/// The characters next to a range.
struct Place {
    before: Option<char>,
    after: Option<char>,
}

impl Place {
    fn new(text: &Snapshot, range: &Range<usize>) -> Self {
        let before = text.clip_offset(range.start.saturating_sub(1), Bias::Left);
        let after = text.clip_offset((range.end + 1).min(text.len()), Bias::Right);
        Self {
            before: text.slice(before..range.start).chars().next_back(),
            after: text.slice(range.end..after).chars().next(),
        }
    }

    /// Whether a character that is typed here opens a pair. `is_in_pair` says that what follows was
    /// added for another one.
    fn opens(&self, open: char, close: char, is_in_pair: bool) -> bool {
        let is_free = self.after.is_none_or(|after| {
            is_in_pair && after != open || after.is_whitespace() || BEFORE.contains(after)
        });
        let ends_something =
            |before: char| before.is_alphanumeric() || before == open || ENDS.contains(before);
        is_free && (open != close || !self.before.is_some_and(ends_something))
    }
}
