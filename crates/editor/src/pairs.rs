//! Characters that come in pairs while somebody types, such as brackets and quotes.

use crate::{
    change::{Bias, ChangeSet},
    history::EditKind,
    selection::{Selection, Selections},
    snapshot::Snapshot,
    view::{Editor, report},
};
use gpui::{App, Context};
use std::{ops::Range, rc::Rc, sync::Arc};

/// The characters that come in pairs at one place of a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    /// Typing the first one adds the second one behind the caret, or puts both around the selected
    /// text. The two are the same for quotes.
    pub closing: &'static [(char, char)],
    /// Characters that are only put around selected text, one on each side.
    pub around: &'static [char],
}

pub(crate) type PairsAt = Rc<dyn Fn(usize, &App) -> Pairs>;

/// What may follow a caret where a pair is opened, besides blanks.
const BEFORE: &str = ")]}:;>.,!?|*_~=";
/// What a quote does not open after.
const ENDS: &str = ")]}.,!?…";

impl Pairs {
    fn closer(self, typed: char) -> Option<char> {
        let mut closing = self.closing.iter();
        closing.find(|(open, _)| *open == typed).map(|pair| pair.1)
    }

    fn around(self, typed: char) -> Option<char> {
        let is_around = self.around.contains(&typed);
        self.closer(typed).or(is_around.then_some(typed))
    }

    fn is_closer(self, typed: char) -> bool {
        self.closing.iter().any(|(_, close)| *close == typed)
    }
}

/// Edits in order, and the selections after them.
#[derive(Default)]
struct Typing {
    edits: Vec<(Range<usize>, String)>,
    selections: Vec<Selection>,
    closers: Vec<usize>,
    shift: isize,
    /// Whether a pair played a part. Otherwise the text is typed as any other.
    is_paired: bool,
}

impl Typing {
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

impl Editor {
    /// Sets which characters come in pairs at an offset. `pairs` is asked when one character is
    /// typed. There are none at first.
    pub fn set_pairs(&mut self, pairs: impl Fn(usize, &App) -> Pairs + 'static) {
        self.pairs = Some(Rc::new(pairs));
    }

    /// Types a character that opens, closes or goes around something. `false` leaves the text to
    /// the caller. `targets` are the selections, or what an input method composed at each of them.
    pub(crate) fn type_pair(
        &mut self,
        targets: &[Range<usize>],
        text: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut characters = text.chars();
        let (Some(typed), None) = (characters.next(), characters.next()) else {
            return false;
        };
        let Some(pairs_at) = self.pairs.clone() else {
            return false;
        };
        if !self.accepts_typing() || targets.len() != self.selections.len() {
            return false;
        }
        let composed = self.is_composing();
        let mut typing = Typing::default();
        for (index, (selection, target)) in self.selections.iter().zip(targets).enumerate() {
            let pairs = pairs_at(target.start, cx);
            let composed_over = self.composed_over.get(index).filter(|_| composed);
            let is_selected = !composed && !selection.is_caret();
            if let Some(close) = pairs.around(typed) {
                if is_selected {
                    typing.put_around(selection, typed, close);
                    typing.is_paired = true;
                    continue;
                }
                if let Some(over) = composed_over.filter(|over| !over.is_empty()) {
                    let start = typing.replace(target.clone(), format!("{typed}{over}{close}"));
                    let start = start + typed.len_utf8();
                    typing
                        .selections
                        .push(Selection::new(start, start + over.len()));
                    typing.is_paired = true;
                    continue;
                }
            }
            let place = Place::new(&self.display.text, target);
            let closes_over = pairs.is_closer(typed)
                && place.after == Some(typed)
                && self.closers.contains(&target.end);
            let (range, inserted) = if is_selected {
                (target.clone(), typed.to_string())
            } else if closes_over {
                typing.is_paired = true;
                (target.start..target.end + typed.len_utf8(), typed.into())
            } else if let Some(close) = pairs.closer(typed)
                && place.opens(typed, close, self.closers.contains(&target.end))
            {
                typing.is_paired = true;
                let start = typing.replace(target.clone(), format!("{typed}{close}"));
                let caret = start + typed.len_utf8();
                typing.closers.push(caret);
                typing.selections.push(Selection::caret(caret));
                continue;
            } else {
                (target.clone(), typed.into())
            };
            let caret = typing.replace(range, inserted) + typed.len_utf8();
            let caret = Selection::caret(caret).with_affinity(Bias::Left);
            typing.selections.push(caret);
        }
        if !typing.is_paired {
            return false;
        }
        let primary = self.primary_index();
        let primary = typing.selections.swap_remove(primary);
        let after = Selections::new(primary, typing.selections);
        let edits = typing.edits.into_iter();
        let edits = edits.map(|(range, text)| (range, Arc::from(text)));
        report(self.transact(edits, EditKind::Typing, |_| after, cx));
        self.closers.extend(typing.closers);
        true
    }

    /// The two characters around a caret when they are an empty pair.
    pub(crate) fn empty_pair_around(&self, caret: usize, cx: &App) -> Option<Range<usize>> {
        let place = Place::new(&self.display.text, &(caret..caret));
        let (open, close) = (place.before?, place.after?);
        let pairs = self.pairs.as_ref()?(caret, cx);
        let pair = caret - open.len_utf8()..caret + close.len_utf8();
        let around = Place::new(&self.display.text, &pair);
        let is_run = open == close && (around.before == Some(open) || around.after == Some(open));
        (pairs.closer(open) == Some(close) && !is_run).then_some(pair)
    }

    pub(crate) fn move_closers(&mut self, changes: &ChangeSet) {
        self.closers
            .retain(|closer| !changes.changes_inside(&(*closer..closer + 1)));
        for closer in &mut self.closers {
            *closer = changes.map_offset(*closer, Bias::Right);
        }
    }

    /// Forgets the added characters on lines that every caret has left, so that typing one there
    /// means another one.
    pub(crate) fn forget_left_closers(&mut self) {
        let (text, selections) = (&self.display.text, &self.selections);
        self.closers.retain(|closer| {
            let row = text.row_at(*closer);
            let mut heads = selections.iter().map(|selection| selection.head);
            heads.any(|head| head <= *closer && text.row_at(head) == row)
        });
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
