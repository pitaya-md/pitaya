use std::{cmp::Reverse, ops::Range};

use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

use crate::Entry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match<T> {
    pub item: T,
    pub score: u32,
    /// The byte ranges of the label that match.
    pub ranges: Vec<Range<usize>>,
}

/// The items whose entry has every word of `query` in its label, section, description or keywords,
/// the best first.
pub fn search<'a, T>(
    query: &str,
    items: impl IntoIterator<Item = (T, &'a Entry)>,
) -> Vec<Match<T>> {
    let query = Folded::new(query).text;
    let words: Vec<_> = query.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<_> = items
        .into_iter()
        .filter_map(|(item, entry)| {
            let label = Folded::new(&entry.label);
            let scores = words.iter().map(|word| score(entry, &label.text, word));
            Some(Match {
                item,
                score: scores.sum::<Option<u32>>()?,
                ranges: label.ranges(&words),
            })
        })
        .collect();
    matches.sort_by_key(|found| Reverse(found.score));
    matches
}

/// `None` when the word is nowhere.
fn score(entry: &Entry, label: &str, word: &str) -> Option<u32> {
    let has = |text: &str| Folded::new(text).text.contains(word);
    if label == word {
        Some(100)
    } else if label.starts_with(word) {
        Some(80)
    } else if is_at_word_start(label, word) {
        Some(65)
    } else if label.contains(word) {
        Some(50)
    } else if entry.keywords.iter().any(|keyword| has(keyword)) {
        Some(35)
    } else if has(&entry.section) {
        Some(25)
    } else if has(&entry.description) {
        Some(15)
    } else {
        None
    }
}

fn is_at_word_start(label: &str, word: &str) -> bool {
    let ends_word = |c: char| c.is_whitespace() || "-_/.›".contains(c);
    label
        .match_indices(word)
        .any(|(index, _)| label[..index].ends_with(ends_word))
}

/// Text without case and accents.
struct Folded {
    text: String,
    /// Where each byte of `text` comes from, and the end.
    source: Vec<usize>,
}

impl Folded {
    fn new(original: &str) -> Self {
        let mut text = String::with_capacity(original.len());
        let mut source = Vec::with_capacity(original.len() + 1);
        for (index, character) in original.char_indices() {
            let folded = character.to_lowercase().nfkd();
            text.extend(folded.filter(|c| !is_combining_mark(*c)));
            source.resize(text.len(), index);
        }
        source.push(original.len());
        Self { text, source }
    }

    /// Where the words are in the original text, in order and apart from each other.
    fn ranges(&self, words: &[&str]) -> Vec<Range<usize>> {
        let mut found: Vec<_> = words
            .iter()
            .filter_map(|word| {
                let start = self.text.find(word)?;
                Some(self.source[start]..self.source[start + word.len()])
            })
            .collect();
        found.sort_by_key(|range| range.start);
        let mut ranges: Vec<Range<usize>> = Vec::with_capacity(found.len());
        for range in found {
            match ranges.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => ranges.push(range),
            }
        }
        ranges
    }
}
