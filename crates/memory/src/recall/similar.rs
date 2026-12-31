use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use super::{
    Passage,
    rank::rarity,
    words::{Gist, has_same_negations},
};
use crate::MemoryNote;

/// A memory that is about to be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draft<'a> {
    pub title: &'a str,
    /// The Markdown below the title.
    pub text: &'a str,
    pub project: Option<&'a str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Similar {
    pub memory: Arc<MemoryNote>,
    /// The start of the memory, enough to judge it. Its path is here too.
    pub passage: Passage,
    pub sureness: Sureness,
    /// From 0 to 1, for sorting and for tuning. Decide with `sureness`.
    pub likeness: f32,
}

/// How sure text matching is that two memories say the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sureness {
    /// The same subject. It may well say something else about it.
    Possible,
    Likely,
    /// The same words, apart from order, endings and filler.
    Same,
}

const POSSIBLE: f32 = 0.35;
const LIKELY: f32 = 0.55;
const SAME: f32 = 0.9;

/// What a memory says, in its title and in all.
#[derive(Clone, Debug)]
pub(super) struct Statement {
    title: Gist,
    whole: Gist,
}

impl Statement {
    pub fn new(title: &str, text: &str) -> Self {
        Self {
            title: Gist::new(title),
            whole: Gist::new(&format!("{title}\n{text}")),
        }
    }

    pub fn words(&self) -> impl Iterator<Item = &String> {
        self.whole.words.iter().chain(&self.whole.decisive)
    }

    /// Two memories say the same when their titles do, or when most of one is in the other.
    pub fn compare(&self, other: &Self, weight: impl Fn(&str) -> f32) -> Option<(Sureness, f32)> {
        let whole = overlap(&self.whole, &other.whole, &weight);
        let title = overlap(&self.title, &other.title, &weight);
        let likeness = whole.max(0.5 * (whole + title));
        let is_decisive = self.whole.decisive == other.whole.decisive
            && has_same_negations(&self.whole, &other.whole);
        let sureness = if likeness >= SAME && is_decisive {
            Sureness::Same
        } else if likeness >= LIKELY {
            Sureness::Likely
        } else if likeness >= POSSIBLE {
            Sureness::Possible
        } else {
            return None;
        };
        Some((sureness, likeness.min(1.0)))
    }
}

/// Words that lead from one memory to the ones that may say the same.
const LEADING_WORDS: usize = 8;

/// Every pair that likely says the same, as places in the list. Two such memories share some of
/// the rarest words of the first, so only those are followed.
pub(super) fn duplicates(statements: &[Statement]) -> Vec<(usize, usize, Sureness, f32)> {
    let mut having: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, statement) in statements.iter().enumerate() {
        for word in statement.words() {
            having.entry(word).or_default().push(index);
        }
    }
    let weight = |word: &str| rarity(statements.len(), having.get(word).map_or(0, Vec::len));
    let mut found = Vec::new();
    for (index, statement) in statements.iter().enumerate() {
        let mut words: Vec<&str> = statement.words().map(String::as_str).collect();
        words.sort_by_key(|word| having.get(word).map_or(0, Vec::len));
        let others: BTreeSet<usize> = words
            .iter()
            .take(LEADING_WORDS)
            .filter_map(|word| having.get(word))
            .flatten()
            .copied()
            .filter(|other| *other != index)
            .collect();
        for other in others {
            let compared = statement.compare(&statements[other], weight);
            if let Some((sureness, likeness)) = compared
                && sureness >= Sureness::Likely
            {
                found.push((index.min(other), index.max(other), sureness, likeness));
            }
        }
    }
    found.sort_by(|left, right| {
        (right.2.cmp(&left.2))
            .then(right.3.total_cmp(&left.3))
            .then((left.0, left.1).cmp(&(right.0, right.1)))
    });
    found.dedup_by_key(|(first, second, ..)| (*first, *second));
    found
}

fn overlap(left: &Gist, right: &Gist, weight: impl Fn(&str) -> f32) -> f32 {
    let weight = |word: &String| weight(word);
    let sum = |gist: &Gist| gist.words.iter().map(weight).sum::<f32>();
    let common: f32 = left.words.intersection(&right.words).map(weight).sum();
    let (left, right) = (sum(left), sum(right));
    let smaller = left.min(right).max(f32::MIN_POSITIVE);
    let both = (left + right).max(f32::MIN_POSITIVE);
    0.5 * common / smaller + 0.5 * (2.0 * common / both)
}
