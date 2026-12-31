use std::{
    cmp::Reverse,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use nucleo_matcher::{
    Config, Matcher, Utf32Str,
    pattern::{Atom, AtomKind, CaseMatching, Normalization},
};

use crate::{
    cancel::{CancelToken, Cancelled},
    fold::{fold, strip_marks},
};

/// Beats the word-start bonus of a match that needs the folder names.
const NAME_BONUS: u32 = 16;
const RECENCY_BONUS: u32 = 24;
/// Beats every other score, which are sums of 16 bits for each word.
const EXACT_BONUS: u32 = 1 << 24;
/// The matcher adds scores in 16 bits, which a longer word would overflow.
const MAX_WORD_CHARS: usize = 64;
const MAX_WORDS: usize = 16;
/// Small enough that a worker the system pauses holds back little work.
const BLOCK_ITEMS: usize = 1_024;
const MIN_BLOCKS_PER_WORKER: usize = 6;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    text: String,
    name_start: usize,
}

impl Candidate {
    pub fn label(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            name_start: 0,
        }
    }

    /// A path with `/` separators. A match within the last part ranks above one that needs the
    /// folders.
    pub fn path(text: impl Into<String>) -> Self {
        let text = text.into();
        let name_start = text.rfind('/').map_or(0, |separator| separator + 1);
        Self { text, name_start }
    }
}

/// Candidates to search. A clone shares them.
#[derive(Clone, Debug, Default)]
pub struct FuzzySet {
    parts: Arc<[Part]>,
    len: usize,
}

#[derive(Clone, Debug)]
struct Part {
    /// How many candidates come before this part.
    start: usize,
    items: Arc<[Item]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FuzzyMatch {
    /// Place of the candidate in the list that built the set.
    pub index: usize,
    pub score: u32,
    /// Byte ranges of the candidate's text to highlight.
    pub ranges: Vec<Range<usize>>,
}

#[derive(Debug)]
struct Item {
    text: Box<str>,
    /// The text without diacritics, when that differs from the text or is not ASCII.
    stripped: Option<Stripped>,
    letters: Letters,
    name_letters: Letters,
    /// In characters of the stripped text.
    name_start: usize,
}

#[derive(Debug)]
enum Stripped {
    Ascii(Box<str>),
    Unicode(Box<[char]>),
}

/// The set of characters in a text. Characters outside `a-z0-9` share the remaining bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Letters(u64);

impl Letters {
    fn of(folded: &str) -> Self {
        Self(folded.chars().fold(0, |bits, character| {
            let bit = match character {
                'a'..='z' => character as u32 - 'a' as u32,
                '0'..='9' => 26 + character as u32 - '0' as u32,
                other => 36 + other as u32 % 28,
            };
            bits | 1 << bit
        }))
    }

    fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl Item {
    fn new(candidate: Candidate) -> Self {
        let Candidate { text, name_start } = candidate;
        let strip = |text: &str| {
            let mut stripped = String::with_capacity(text.len());
            for character in text.chars() {
                strip_marks(character, |c| stripped.push(c));
            }
            stripped
        };
        let stripped_name_start = strip(&text[..name_start]).chars().count();
        let stripped = (!text.is_ascii()).then(|| {
            let stripped = strip(&text);
            if stripped.is_ascii() {
                Stripped::Ascii(stripped.into())
            } else {
                Stripped::Unicode(stripped.chars().collect())
            }
        });
        Self {
            letters: Letters::of(&fold(&text)),
            name_letters: Letters::of(&fold(&text[name_start..])),
            text: text.into(),
            stripped,
            name_start: stripped_name_start,
        }
    }

    fn name(&self) -> &str {
        match self.name_start {
            0 => &self.text,
            _ => self.text.rsplit('/').next().unwrap_or(&self.text),
        }
    }

    fn haystack(&self, start: usize) -> Utf32Str<'_> {
        match &self.stripped {
            None => Utf32Str::Ascii(&self.text.as_bytes()[start..]),
            Some(Stripped::Ascii(text)) => Utf32Str::Ascii(&text.as_bytes()[start..]),
            Some(Stripped::Unicode(text)) => Utf32Str::Unicode(&text[start..]),
        }
    }

    /// Converts sorted places in the stripped text to byte ranges of the original.
    fn source_ranges(&self, places: &[u32]) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut places = places.iter().map(|place| *place as usize).peekable();
        let mut stripped_end = 0;
        for (offset, character) in self.text.char_indices() {
            let end = offset + character.len_utf8();
            let before = stripped_end;
            strip_marks(character, |_| stripped_end += 1);
            let is_mark = stripped_end == before;
            let mut is_matched = false;
            while places.next_if(|place| *place < stripped_end).is_some() {
                is_matched = true;
            }
            match ranges.last_mut() {
                Some(last) if last.end == offset && (is_matched || is_mark) => last.end = end,
                _ if is_matched => ranges.push(offset..end),
                _ => {}
            }
        }
        ranges
    }
}

impl FromIterator<Candidate> for FuzzySet {
    fn from_iter<T: IntoIterator<Item = Candidate>>(candidates: T) -> Self {
        Self::from_parts([candidates.into_iter().map(Item::new).collect()])
    }
}

impl FuzzySet {
    fn from_parts(items: impl IntoIterator<Item = Arc<[Item]>>) -> Self {
        let mut len = 0;
        let parts = items
            .into_iter()
            .map(|items| {
                let start = len;
                len += items.len();
                Part { start, items }
            })
            .collect();
        Self { parts, len }
    }

    /// One set with the candidates of others in the given order. It shares them, so a long list
    /// that is kept in parts only prepares the part that changed.
    pub fn join<'a>(sets: impl IntoIterator<Item = &'a FuzzySet>) -> Self {
        let parts = sets.into_iter().flat_map(|set| set.parts.iter());
        Self::from_parts(parts.map(|part| part.items.clone()))
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn item(&self, index: usize) -> &Item {
        let part = self.parts.partition_point(|part| part.start <= index) - 1;
        let part = &self.parts[part];
        &part.items[index - part.start]
    }

    /// Best match first. Every word of the query must match, in any order.
    ///
    /// `recent` lists candidates by index, the most recent first. An empty query returns those,
    /// then the rest in their original order.
    pub fn search(
        &self,
        query: &str,
        recent: &[usize],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<FuzzyMatch>, Cancelled> {
        cancel.check()?;
        let query = fold(query);
        let words = query.split_whitespace().take(MAX_WORDS).map(|word| {
            let end = word.char_indices().nth(MAX_WORD_CHARS);
            &word[..end.map_or(word.len(), |(end, _)| end)]
        });
        let scan = Scan {
            letters: Letters::of(&words.clone().collect::<String>()),
            query: query.trim(),
            words: words
                .map(|word| {
                    let (case, marks) = (CaseMatching::Ignore, Normalization::Never);
                    Atom::new(word, case, marks, AtomKind::Fuzzy, false)
                })
                .collect(),
            recent,
            cancel,
        };
        if scan.words.is_empty() {
            return Ok(self.unfiltered(recent, limit));
        }
        let mut found = self.scan(&scan)?;
        let best_first = |entry: &(u32, usize)| {
            let (score, index) = *entry;
            (Reverse(score), self.item(index).text.len(), index)
        };
        if limit < found.len() {
            found.select_nth_unstable_by_key(limit, best_first);
            found.truncate(limit);
        }
        found.sort_unstable_by_key(best_first);
        let mut matcher = scan.matcher();
        Ok(found
            .into_iter()
            .map(|(score, index)| FuzzyMatch {
                index,
                score,
                ranges: scan.ranges(self.item(index), &mut matcher),
            })
            .collect())
    }

    fn unfiltered(&self, recent: &[usize], limit: usize) -> Vec<FuzzyMatch> {
        let known = recent.iter().copied().filter(|index| *index < self.len());
        let rest = (0..self.len()).filter(|index| !recent.contains(index));
        known
            .chain(rest)
            .take(limit)
            .map(|index| FuzzyMatch {
                index,
                score: 0,
                ranges: Vec::new(),
            })
            .collect()
    }

    fn scan(&self, scan: &Scan<'_>) -> Result<Vec<(u32, usize)>, Cancelled> {
        let blocks: Vec<(usize, &[Item])> = self
            .parts
            .iter()
            .flat_map(|part| {
                let starts = (part.start..).step_by(BLOCK_ITEMS);
                starts.zip(part.items.chunks(BLOCK_ITEMS))
            })
            .collect();
        let workers = thread::available_parallelism()
            .map_or(1, usize::from)
            .min(self.len().div_ceil(BLOCK_ITEMS * MIN_BLOCKS_PER_WORKER));
        let next = AtomicUsize::new(0);
        let work = || scan.run(&blocks, &next);
        thread::scope(|scope| {
            let others: Vec<_> = (1..workers).map(|_| scope.spawn(work)).collect();
            let mut found = work()?;
            for other in others {
                match other.join() {
                    Ok(more) => found.extend(more?),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            Ok(found)
        })
    }
}

struct Scan<'a> {
    /// Folded, as the words are.
    query: &'a str,
    words: Vec<Atom>,
    letters: Letters,
    recent: &'a [usize],
    cancel: &'a CancelToken,
}

impl Scan<'_> {
    fn matcher(&self) -> Matcher {
        let mut config = Config::DEFAULT.match_paths();
        config.normalize = false;
        Matcher::new(config)
    }

    fn run(
        &self,
        blocks: &[(usize, &[Item])],
        next: &AtomicUsize,
    ) -> Result<Vec<(u32, usize)>, Cancelled> {
        let mut matcher = self.matcher();
        let mut found = Vec::new();
        loop {
            self.cancel.check()?;
            let Some((start, items)) = blocks.get(next.fetch_add(1, Ordering::Relaxed)) else {
                return Ok(found);
            };
            for (offset, item) in items.iter().enumerate() {
                if item.letters.contains(self.letters)
                    && let Some(score) = self.score(item, &mut matcher)
                {
                    let index = start + offset;
                    found.push((score + self.recency(index), index));
                }
            }
        }
    }

    fn score(&self, item: &Item, matcher: &mut Matcher) -> Option<u32> {
        if item.name_letters.contains(self.letters)
            && let Some(score) = self.score_text(item.haystack(item.name_start), matcher)
        {
            let is_exact = item.name_letters == self.letters && fold(item.name()) == self.query;
            let exact = if is_exact { EXACT_BONUS } else { 0 };
            return Some(score + NAME_BONUS + exact);
        }
        if item.name_start == 0 {
            return None;
        }
        self.score_text(item.haystack(0), matcher)
    }

    fn score_text(&self, text: Utf32Str<'_>, matcher: &mut Matcher) -> Option<u32> {
        self.words.iter().try_fold(0, |total, word| {
            Some(total + u32::from(word.score(text, matcher)?))
        })
    }

    fn recency(&self, index: usize) -> u32 {
        let recent = self.recent.iter().take(RECENCY_BONUS as usize);
        recent
            .zip((1..=RECENCY_BONUS).rev())
            .find_map(|(recent, bonus)| (*recent == index).then_some(bonus))
            .unwrap_or(0)
    }

    fn ranges(&self, item: &Item, matcher: &mut Matcher) -> Vec<Range<usize>> {
        let mut places = Vec::new();
        for start in [item.name_start, 0] {
            places.clear();
            let text = item.haystack(start);
            let is_match = self
                .words
                .iter()
                .all(|word| word.indices(text, matcher, &mut places).is_some());
            if is_match {
                for place in &mut places {
                    *place += start as u32;
                }
                break;
            }
        }
        places.sort_unstable();
        item.source_ranges(&places)
    }
}
