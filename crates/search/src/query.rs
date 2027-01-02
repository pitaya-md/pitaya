use std::ops::Range;

use crate::{
    distance::{Comparison, TypoMatcher, allowed_typos},
    document::Note,
    fold::fold,
    letters::Letters,
    tokens::tokenize,
};

/// Terms past this count add latency without changing what a person sees.
const MAX_CLAUSES: usize = 32;
const PREFIX_WEIGHT: f32 = 0.5;
const PREFIX_LENGTH_PENALTY: f32 = 0.3;
const TYPO_WEIGHT: f32 = 0.3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKey {
    Path,
    File,
    Tag,
}

impl FilterKey {
    pub const ALL: [Self; 3] = [Self::Path, Self::File, Self::Tag];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::File => "file",
            Self::Tag => "tag",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Text,
    Phrase,
    Filter(FilterKey),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryToken {
    pub kind: TokenKind,
    pub value: String,
    pub range: Range<usize>,
}

/// A parsed query: free words, `"exact phrases"`, and `tag:`, `path:` and `file:` filters.
///
/// A note matches when it has every phrase and passes every kind of filter. Without a phrase it
/// must also have at least one of the words. Two filters of the same kind are alternatives.
#[derive(Clone, Debug, Default)]
pub struct Query {
    tokens: Vec<QueryToken>,
    pub(crate) clauses: Vec<Clause>,
    pub(crate) filters: Filters,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Clause {
    pub leading: Vec<String>,
    pub last: String,
    pub last_match: TermMatch,
    pub required: bool,
    /// Replaces the rarity of the term.
    pub weight: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TermMatch {
    Exact,
    Prefix,
    PrefixOrTypo,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Filters {
    tags: Vec<String>,
    folders: Vec<String>,
    files: Vec<String>,
}

impl Query {
    pub fn parse(raw: &str) -> Self {
        let mut query = Self::default();
        let mut offset = 0;
        let mut text_start = 0;
        while offset < raw.len() {
            if let Some(token) = read_filter(raw, offset).or_else(|| read_phrase(raw, offset)) {
                query.push_text(raw, text_start..offset);
                offset = token.range.end;
                text_start = offset;
                query.push_token(raw, token);
            } else {
                offset += raw[offset..].chars().next().map_or(1, char::len_utf8);
            }
        }
        query.push_text(raw, text_start..raw.len());
        query
    }

    /// Matches notes with any of the words, which are neither syntax nor prefixes and have no typos.
    /// The weights take the place of how rare each word is, so that the scores of several indexes
    /// can be compared. A score stays below the sum of the weights.
    pub fn weighted<'a>(words: impl IntoIterator<Item = (&'a str, f32)>) -> Self {
        let mut query = Self::default();
        for (word, weight) in words {
            query.push_clause(word, TermMatch::Exact, false, Some(weight));
        }
        query
    }

    pub fn tokens(&self) -> &[QueryToken] {
        &self.tokens
    }

    pub fn is_empty(&self) -> bool {
        self.clauses.is_empty() && self.filters.is_empty()
    }

    fn push_token(&mut self, raw: &str, token: QueryToken) {
        match token.kind {
            TokenKind::Filter(key) => self.filters.push(key, &token.value),
            TokenKind::Phrase => {
                let is_open = !raw[token.range.start + 1..token.range.end].ends_with('"');
                let last_match = if is_open {
                    TermMatch::Prefix
                } else {
                    TermMatch::Exact
                };
                self.push_clause(&token.value, last_match, true, None);
            }
            TokenKind::Text => {
                for word in token.value.split_whitespace() {
                    self.push_clause(word, TermMatch::PrefixOrTypo, false, None);
                }
            }
        }
        self.tokens.push(token);
    }

    fn push_text(&mut self, raw: &str, range: Range<usize>) {
        let value = raw[range.clone()].trim();
        if !value.is_empty() {
            let token = QueryToken {
                kind: TokenKind::Text,
                value: value.to_owned(),
                range,
            };
            self.push_token(raw, token);
        }
    }

    fn push_clause(
        &mut self,
        text: &str,
        last_match: TermMatch,
        required: bool,
        weight: Option<f32>,
    ) {
        let Some(clause) = Clause::new(text, last_match, required, weight) else {
            return;
        };
        if self.clauses.len() < MAX_CLAUSES && !self.clauses.contains(&clause) {
            self.clauses.push(clause);
        }
    }
}

pub fn remove_token(raw: &str, token: &QueryToken) -> String {
    let before = raw.get(..token.range.start).unwrap_or(raw);
    let after = raw.get(token.range.end..).unwrap_or_default();
    before
        .split_whitespace()
        .chain(after.split_whitespace())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn read_filter(raw: &str, start: usize) -> Option<QueryToken> {
    if raw[..start].ends_with(char::is_alphanumeric) {
        return None;
    }
    let rest = &raw[start..];
    let key = FilterKey::ALL.into_iter().find(|key| {
        let name = key.name();
        rest.get(..name.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(name))
            && rest[name.len()..].starts_with(':')
    })?;
    let value_start = start + key.name().len() + 1;
    let typed = &raw[value_start..];
    let (value, length) = match typed
        .strip_prefix('"')
        .and_then(|quoted| quoted.split_once('"'))
    {
        Some((value, _)) => (value, value.len() + 2),
        None => {
            let length = typed.find(char::is_whitespace).unwrap_or(typed.len());
            (&typed[..length], length)
        }
    };
    (!value.trim().is_empty()).then(|| QueryToken {
        kind: TokenKind::Filter(key),
        value: value.to_owned(),
        range: start..value_start + length,
    })
}

fn read_phrase(raw: &str, start: usize) -> Option<QueryToken> {
    let typed = raw[start..].strip_prefix('"')?;
    if raw[..start].ends_with(char::is_alphanumeric) {
        return None;
    }
    let closed = typed.find('"');
    let value = &typed[..closed.unwrap_or(typed.len())];
    Some(QueryToken {
        kind: TokenKind::Phrase,
        value: value.trim().to_owned(),
        range: start..start + 1 + value.len() + usize::from(closed.is_some()),
    })
}

impl Filters {
    pub fn is_empty(&self) -> bool {
        self.tags.is_empty() && self.folders.is_empty() && self.files.is_empty()
    }

    pub fn accept(&self, note: &Note) -> bool {
        let any = |filters: &[String], test: &dyn Fn(&str) -> bool| {
            filters.is_empty() || filters.iter().any(|filter| test(filter))
        };
        any(&self.folders, &|folder| {
            note.folded_folder().starts_with(folder)
        }) && any(&self.files, &|file| note.folded_title().contains(file))
            && any(&self.tags, &|tag| note.folded_tags().contains(tag))
    }

    fn push(&mut self, key: FilterKey, value: &str) {
        match key {
            FilterKey::Tag => self.tags.push(fold(value.trim_start_matches('#'))),
            FilterKey::Path => self.folders.push(fold(value.trim_start_matches('/'))),
            FilterKey::File => self.files.push(fold(value)),
        }
    }
}

impl Clause {
    /// `None` when the text has no word.
    pub fn new(
        text: &str,
        last_match: TermMatch,
        required: bool,
        weight: Option<f32>,
    ) -> Option<Self> {
        let mut terms: Vec<String> = tokenize(text).into_iter().map(|token| token.term).collect();
        let last = terms.pop()?;
        Some(Self {
            last_match: if terms.is_empty() || last_match == TermMatch::Exact {
                last_match
            } else {
                TermMatch::Prefix
            },
            leading: terms,
            last,
            required,
            weight,
        })
    }

    pub fn last_pattern(&self) -> TermPattern<'_> {
        TermPattern::new(&self.last, self.last_match)
    }
}

pub(crate) struct TermPattern<'a> {
    pub term: &'a str,
    characters: usize,
    length: f32,
    letters: Letters,
    accepts_prefix: bool,
    typos: Option<TypoMatcher>,
}

pub(crate) enum TermScore {
    Exact,
    Prefix(f32),
    Typo(f32),
}

impl TermScore {
    pub fn weight(&self) -> f32 {
        match self {
            Self::Exact => 1.0,
            Self::Prefix(weight) | Self::Typo(weight) => *weight,
        }
    }
}

impl<'a> TermPattern<'a> {
    fn new(term: &'a str, mode: TermMatch) -> Self {
        let characters = term.chars().count();
        let limit = allowed_typos(characters);
        Self {
            term,
            characters,
            length: characters as f32,
            letters: Letters::of(term),
            accepts_prefix: mode != TermMatch::Exact,
            typos: (mode == TermMatch::PrefixOrTypo && limit > 0)
                .then(|| TypoMatcher::new(term, limit)),
        }
    }

    pub fn accepts_prefix(&self) -> bool {
        self.accepts_prefix
    }

    pub fn score_prefix(&self, candidate: &str) -> Option<TermScore> {
        let rest = candidate.strip_prefix(self.term)?;
        if rest.is_empty() {
            return Some(TermScore::Exact);
        }
        self.accepts_prefix.then(|| {
            let extra = rest.chars().count() as f32;
            let weight =
                PREFIX_WEIGHT * self.length / (self.length + PREFIX_LENGTH_PENALTY * extra);
            TermScore::Prefix(weight)
        })
    }

    /// `None` when the pattern does not tolerate typos.
    pub fn compare_typo(&mut self, candidate: &str, shared: usize) -> Option<Comparison> {
        Some(self.typos.as_mut()?.compare(candidate, shared))
    }

    pub fn typo_score(&self, distance: u8) -> TermScore {
        TermScore::Typo(TYPO_WEIGHT * self.length / (self.length + f32::from(distance)))
    }

    pub fn score(&mut self, candidate: &str) -> Option<TermScore> {
        if let Some(score) = self.score_prefix(candidate) {
            return Some(score);
        }
        let edits = allowed_typos(self.characters);
        // Each edit changes the length by one at most.
        let difference = candidate.chars().count().abs_diff(self.characters);
        if difference > usize::from(edits)
            || !(self.letters).can_be_within(Letters::of(candidate), edits.into())
        {
            return None;
        }
        match self.compare_typo(candidate, 0)? {
            Comparison::Within(distance) => Some(self.typo_score(distance)),
            Comparison::Beyond | Comparison::BeyondPrefix(_) => None,
        }
    }
}
