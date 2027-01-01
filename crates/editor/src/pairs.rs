//! Characters that come in pairs while somebody types, such as brackets and quotes.

use crate::view::{Editor, report};
use gpui::{App, Context};
use std::{ops::Range, rc::Rc, sync::Arc};
use text::{EditKind, PairTarget, Pairs, TypedPair, empty_pair_around};

pub(crate) type PairsAt = Rc<dyn Fn(usize, &App) -> Pairs>;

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
        let is_composing = self.is_composing();
        let targets = self.selections.iter().zip(targets).enumerate();
        let targets = targets.map(|(index, (selection, range))| PairTarget {
            selection,
            range: range.clone(),
            composed_over: is_composing
                .then(|| self.composed_over.get(index).map_or("", |over| &**over)),
            pairs: pairs_at(range.start, cx),
        });
        let text = &self.display.text;
        let Some(pair) = TypedPair::new(text, typed, targets, self.primary_index(), &self.closers)
        else {
            return false;
        };
        let edits = pair.edits.iter();
        let edits = edits.map(|(range, text)| (range.clone(), Arc::from(text.as_str())));
        let after = pair.selections.clone();
        report(self.transact(edits, EditKind::Typing, |_| after, cx));
        self.closers.add(&pair);
        true
    }

    /// The two characters around a caret when they are an empty pair.
    pub(crate) fn empty_pair_around(&self, caret: usize, cx: &App) -> Option<Range<usize>> {
        let pairs = self.pairs.as_ref()?(caret, cx);
        empty_pair_around(&self.display.text, caret, pairs)
    }
}
