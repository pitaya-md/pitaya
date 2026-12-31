use std::ops::Range;

use serde::{Deserialize, Serialize};

/// How much text around the quote tells it from other places with the same words.
const CONTEXT: usize = 32;

/// The part of a note that a thread is about. It counts in UTF-16 code units from the start of the
/// body, which is the note without its frontmatter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub quote: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub from: usize,
    #[serde(default)]
    pub to: usize,
}

impl Anchor {
    /// `range` is in bytes of `body`, on character boundaries.
    pub fn of(body: &str, range: Range<usize>) -> Self {
        let quote = &body[range.clone()];
        let from = utf16_len(&body[..range.start]);
        Self {
            quote: quote.to_owned(),
            prefix: end_of(&body[..range.start], CONTEXT).to_owned(),
            suffix: start_of(&body[range.end..], CONTEXT).to_owned(),
            from,
            to: from + utf16_len(quote),
        }
    }

    /// The bytes of `body` that the thread is about now: where the text was, or else the place with
    /// the same words that fits best. `None` when the words are gone.
    pub fn find(&self, body: &str) -> Option<Range<usize>> {
        if self.quote.is_empty() {
            return None;
        }
        let expected = start_of(body, self.from).len();
        let is_there = body[expected..].starts_with(&self.quote);
        if is_there {
            return Some(expected..expected + self.quote.len());
        }
        let mut best: Option<(f64, usize)> = None;
        let mut start = 0;
        while let Some(found) = body[start..].find(&self.quote) {
            let place = start + found;
            let score = self.score(body, place, expected);
            if best.is_none_or(|(known, _)| score > known) {
                best = Some((score, place));
            }
            let step = body[place..].chars().next().map_or(1, char::len_utf8);
            start = place + step;
        }
        best.map(|(_, place)| place..place + self.quote.len())
    }

    /// Whether a place that [`Anchor::find`] gave is the text itself, and not only the same words
    /// somewhere else: it did not move, or at least half of the text around it is the same.
    pub fn is_surely_at(&self, body: &str, place: &Range<usize>) -> bool {
        let context = utf16_len(&self.prefix) + utf16_len(&self.suffix);
        let is_same_context = context > 0 && self.context_at(body, place.start) * 2 >= context;
        place.start == start_of(body, self.from).len() || is_same_context
    }

    /// Shared context counts most. The distance only decides between places that share as much.
    fn score(&self, body: &str, place: usize, expected: usize) -> f64 {
        let distance = place.abs_diff(expected) as f64 / body.len().max(1) as f64;
        self.context_at(body, place) as f64 - distance
    }

    fn context_at(&self, body: &str, place: usize) -> usize {
        let before = body[..place].chars().rev();
        let after = body[place + self.quote.len()..].chars();
        shared(before, self.prefix.chars().rev()) + shared(after, self.suffix.chars())
    }
}

fn shared(left: impl Iterator<Item = char>, right: impl Iterator<Item = char>) -> usize {
    left.zip(right)
        .take_while(|(left, right)| left == right)
        .map(|(shared, _)| shared.len_utf16())
        .sum()
}

fn utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

/// The longest start of `text` with at most `units` UTF-16 code units.
fn start_of(text: &str, units: usize) -> &str {
    let mut left = units;
    let end = text.char_indices().find(|(_, letter)| {
        let fits = letter.len_utf16() <= left;
        left = left.saturating_sub(letter.len_utf16());
        !fits
    });
    &text[..end.map_or(text.len(), |(end, _)| end)]
}

fn end_of(text: &str, units: usize) -> &str {
    let mut left = units;
    let start = text.char_indices().rev().find(|(_, letter)| {
        let fits = letter.len_utf16() <= left;
        left = left.saturating_sub(letter.len_utf16());
        !fits
    });
    &text[start.map_or(0, |(start, letter)| start + letter.len_utf8())..]
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn offsets_count_as_in_the_typescript_apps() {
        let body = "Olá 👋 mundo";
        let start = body.find("mundo").unwrap();
        let anchor = Anchor::of(body, start..body.len());
        assert_eq!((anchor.from, anchor.to), (7, 12));
        assert_eq!(anchor.prefix, "Olá 👋 ");
        assert_eq!(anchor.find(body), Some(start..body.len()));
    }

    #[test]
    fn context_never_splits_an_emoji() {
        let body = format!("👋{}quote", "a".repeat(31));
        let anchor = Anchor::of(&body, body.len() - 5..body.len());
        assert_eq!(anchor.prefix, "a".repeat(31));
    }

    #[test]
    fn a_moved_quote_is_found_by_the_text_around_it() {
        let body = "Buy milk today. Sell milk tomorrow.";
        let place = body.rfind("milk").unwrap();
        let anchor = Anchor::of(body, place..place + 4);
        let edited = "Call Ada and Bob. Buy milk today. Sell milk tomorrow.";
        let place = edited.rfind("milk").unwrap();
        assert_eq!(anchor.find(edited), Some(place..place + 4));
        assert_eq!(anchor.find("Nothing left"), None);
    }
}
