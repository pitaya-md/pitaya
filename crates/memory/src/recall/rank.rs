use std::collections::{BTreeMap, BTreeSet};

use search::{Query, Snapshot};

use super::words::terms;

/// More words make a query slower and hardly better.
const MAX_WORDS: usize = 32;
/// A word that comes back says little more than a word that is there.
const MOST_FOR_A_WORD: f32 = 1.3;

/// The words of a query and how well each one tells notes apart.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Weights(BTreeMap<String, f32>);

impl Weights {
    pub fn new(words: impl IntoIterator<Item = String>, indexes: &[&Snapshot]) -> Self {
        let notes: usize = indexes.iter().map(|index| index.len()).sum();
        let weights = words
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|word| {
                let having = indexes.iter().map(|index| index.count(&word)).sum();
                (word, rarity(notes, having))
            })
            .collect();
        Self(weights)
    }

    /// Finds the notes that have any of the words that say the most.
    pub fn query(&self) -> Query {
        let mut words: Vec<(&String, &f32)> = self.0.iter().collect();
        words.sort_by(|left, right| right.1.total_cmp(left.1));
        Query::weighted(
            words
                .into_iter()
                .take(MAX_WORDS)
                .map(|(word, weight)| (word.as_str(), *weight)),
        )
    }

    pub fn of(&self, word: &str) -> f32 {
        self.0.get(word).copied().unwrap_or(0.0)
    }

    pub fn total(&self) -> f32 {
        self.0.values().sum()
    }

    /// How much of the query the text answers, from 0 to 1. A word in a heading counts as much as
    /// one that comes back often.
    pub fn answered_by(&self, headings: &str, text: &str) -> f32 {
        let mut found: BTreeMap<String, usize> = BTreeMap::new();
        let in_headings = terms(headings);
        for term in in_headings
            .iter()
            .chain(&in_headings)
            .cloned()
            .chain(terms(text))
        {
            if self.0.contains_key(&term) {
                *found.entry(term).or_default() += 1;
            }
        }
        let answered: f32 = found
            .iter()
            .map(|(word, count)| {
                let strength = (1.0 + 0.1 * (count - 1) as f32).min(MOST_FOR_A_WORD);
                self.of(word) * strength
            })
            .sum();
        answered / (self.total() * MOST_FOR_A_WORD).max(f32::MIN_POSITIVE)
    }
}

/// How much a word tells about the notes that have it.
pub(super) fn rarity(notes: usize, having: usize) -> f32 {
    let (notes, having) = (notes as f32, having as f32);
    (1.0 + (notes - having + 0.5) / (having + 0.5)).ln()
}
