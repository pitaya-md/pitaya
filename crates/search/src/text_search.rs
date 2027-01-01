use std::{cmp::Ordering, ops::Range, sync::Arc};

use crate::{
    cancel::{CancelToken, Cancelled},
    document::Note,
    filter::{Filter, FilterError},
    matches::Matches,
    query::{Query, TokenKind},
    snapshot::{SearchResults, Snapshot},
};

/// A [`Query`] that can also ask for what is in one part of the text, with the operators of a
/// [`Filter`] that are about text: `line:`, `block:`, `section:`, `task:`, `task-todo:`,
/// `task-done:`, `match-case:`, `ignore-case:` and `/a regular expression/`.
///
/// A note has to pass all of them, and the words outside of them rank it. `OR`, `-` and parentheses
/// only mean something inside of them. Without any of them it is the same as the query alone.
#[derive(Clone, Debug)]
pub struct TextSearch {
    query: Query,
    filter: Option<Filter>,
    chips: Vec<Range<usize>>,
}

impl TextSearch {
    pub fn parse(raw: &str) -> Result<Self, FilterError> {
        let (filter, operators) = Filter::parse_operators(raw)?;
        let query = match operators.is_empty() {
            true => Query::parse(raw),
            false => Query::parse(&without(raw, &operators)),
        };
        let mut chips = operators;
        let tokens = query.tokens().iter();
        let filters = tokens.filter(|token| matches!(token.kind, TokenKind::Filter(_)));
        chips.extend(filters.map(|token| token.range.clone()));
        chips.sort_unstable_by_key(|chip| chip.start);
        Ok(Self {
            query,
            filter,
            chips,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.query.is_empty() && self.filter.is_none()
    }

    /// The parts of what was typed that are not text to look for, as byte ranges.
    pub fn chips(&self) -> &[Range<usize>] {
        &self.chips
    }

    /// Finds the first notes in the order of `compare`, as [`Snapshot::search_sorted`] does. `read`
    /// gives the whole text of a note, which only the operators ask for.
    pub fn run(
        &self,
        index: &Snapshot,
        limit: usize,
        read: impl Fn(&str) -> Option<Arc<str>> + Sync,
        cancel: &CancelToken,
        compare: impl Fn(&Note, &Note) -> Ordering,
    ) -> Result<SearchResults, Cancelled> {
        let Some(filter) = &self.filter else {
            return index.search_sorted(&self.query, limit, cancel, compare);
        };
        let filter = filter.prepare(index, &[], read, cancel)?;
        let accept = |note: &Note| filter.accepts(note);
        index.search_with(&self.query, limit, cancel, accept, compare)
    }

    /// Byte ranges of plain text, such as a title, that the words match.
    pub fn highlights(&self, text: &str) -> Vec<Range<usize>> {
        self.query.highlights(text)
    }

    /// What matches in the Markdown of a note, whose body starts at `body`.
    pub fn matches(&self, text: &str, body: usize, max_snippets: usize) -> Matches {
        let places = self.filter.as_ref().map(|filter| filter.places(text));
        let places = places.unwrap_or_default().into_iter();
        let places = places.filter(|place| place.start >= body);
        let places = places.map(|place| place.start - body..place.end - body);
        self.query.matches_and(&text[body..], places, max_snippets)
    }
}

/// The rest keeps its places.
fn without(raw: &str, operators: &[Range<usize>]) -> String {
    let mut rest = String::with_capacity(raw.len());
    for operator in operators {
        rest.push_str(&raw[rest.len()..operator.start]);
        rest.extend(std::iter::repeat_n(' ', operator.len()));
    }
    rest.push_str(&raw[rest.len()..]);
    rest
}
