use std::{collections::BTreeMap, ops::Range, sync::Arc};

use language::tr;
use pdf::PageText;
use regex::{Regex, RegexBuilder};

/// A match: the page, and the number of the match on it.
type Found = (usize, usize);

/// The matches of one text in the pages that were searched so far.
pub(crate) struct Search {
    query: Regex,
    /// Where the first match should be.
    start: usize,
    pages: BTreeMap<usize, Vec<Range<usize>>>,
    current: Option<Found>,
}

impl Search {
    /// `None` when there is nothing to search for.
    pub fn new(text: &str, start: usize) -> Option<Self> {
        let words: Vec<_> = text.split_whitespace().map(regex::escape).collect();
        let query = RegexBuilder::new(&words.join(r"\s+"))
            .case_insensitive(true)
            .build()
            .ok()?;
        (!words.is_empty()).then_some(Self {
            query,
            start,
            pages: BTreeMap::new(),
            current: None,
        })
    }

    pub fn query(&self) -> &Regex {
        &self.query
    }

    pub fn matches_of(query: &Regex, text: &Arc<PageText>) -> Vec<Range<usize>> {
        let found = query.find_iter(&text.text);
        found.map(|found| found.range()).collect()
    }

    pub fn has_searched(&self, page: usize) -> bool {
        self.pages.contains_key(&page)
    }

    /// Whether the first match is there now, so that it should show.
    pub fn add(&mut self, pages: Vec<(usize, Vec<Range<usize>>)>) -> bool {
        self.pages.extend(pages);
        if self.current.is_some() {
            return false;
        }
        self.current = self.from(self.start);
        self.current.is_some()
    }

    fn from(&self, page: usize) -> Option<Found> {
        let after = self.pages.range(page..).chain(self.pages.range(..page));
        let mut with_matches = after.filter(|(_, matches)| !matches.is_empty());
        with_matches.next().map(|(page, _)| (*page, 0))
    }

    pub fn step(&mut self, forward: bool) {
        let Some((page, index)) = self.current else {
            return;
        };
        let count = self.pages.get(&page).map_or(0, Vec::len);
        self.current = if forward && index + 1 < count {
            Some((page, index + 1))
        } else if forward {
            self.from(page + 1)
        } else if index > 0 {
            Some((page, index - 1))
        } else {
            let before = self.pages.range(..page).rev();
            let mut before = before.chain(self.pages.range(page..).rev());
            let found = before.find(|(_, matches)| !matches.is_empty());
            found.map(|(page, matches)| (*page, matches.len() - 1))
        };
    }

    pub fn current(&self) -> Option<(usize, Range<usize>)> {
        let (page, index) = self.current?;
        Some((page, self.pages.get(&page)?.get(index)?.clone()))
    }

    pub fn on_page(&self, page: usize) -> &[Range<usize>] {
        self.pages.get(&page).map_or(&[], Vec::as_slice)
    }

    /// `is_done` says whether all pages were searched.
    pub fn status(&self, is_done: bool) -> String {
        let count: usize = self.pages.values().map(Vec::len).sum();
        let more = if is_done { "" } else { "…" };
        match self.current {
            Some((page, index)) => {
                let before: usize = self.pages.range(..page).map(|(_, found)| found.len()).sum();
                let place = tr!("{number} of {count}", number = before + index + 1);
                format!("{place}{more}")
            }
            None if is_done => tr!("Not found").to_string(),
            None => tr!("Searching…").to_string(),
        }
    }
}
