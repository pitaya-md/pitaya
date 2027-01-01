use std::{collections::VecDeque, ops::Range};

use crate::{
    plain_text::PlainText,
    query::{Clause, Query, TermPattern, TermScore},
    tokens::{Token, for_each_token},
};

const CONTEXT_CHARS: usize = 60;
const ELLIPSIS: char = '…';
const MOST_BEFORE_MARK: usize = 16;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Matches {
    /// Byte ranges of the Markdown body.
    pub ranges: Vec<Range<usize>>,
    pub snippets: Vec<Snippet>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snippet {
    /// Zero-based line of the body that holds the first match.
    pub line: usize,
    pub text: String,
    /// Byte ranges of `text`.
    pub highlights: Vec<Range<usize>>,
}

impl Query {
    pub fn matches(&self, body: &str, max_snippets: usize) -> Matches {
        self.matches_and(body, [], max_snippets)
    }

    /// Also shows these places of the body.
    pub(crate) fn matches_and(
        &self,
        body: &str,
        places: impl IntoIterator<Item = Range<usize>>,
        max_snippets: usize,
    ) -> Matches {
        let plain = PlainText::parse(body);
        let mut found = self.highlights(&plain.text);
        let places = places.into_iter();
        let mut places = places.filter_map(|place| shown_part(&plain, body, &place));
        if let Some(first) = places.next() {
            found.push(first);
            found.extend(places);
            found = join_overlaps(found);
        }
        let mut snippets: Vec<Snippet> = Vec::new();
        let mut covered = 0;
        for first in &found {
            if snippets.len() == max_snippets {
                break;
            }
            if first.start < covered {
                continue;
            }
            let window = context(&plain.text, first);
            covered = window.end;
            let source = plain.source_range(first).start;
            let line = body[..source].matches('\n').count();
            snippets.push(snippet(&plain.text, window, &found, line));
        }
        Matches {
            ranges: found
                .iter()
                .map(|range| plain.source_range(range))
                .collect(),
            snippets,
        }
    }

    /// Byte ranges of plain text, such as a title, that the query matches.
    pub fn highlights(&self, text: &str) -> Vec<Range<usize>> {
        let mut ranges = Vec::new();
        for_each_match(&self.clauses, text, |range| ranges.push(range));
        join_overlaps(ranges)
    }
}

/// Visits what the clauses match in plain text. The ranges can overlap.
pub(crate) fn for_each_match<'a>(
    clauses: impl IntoIterator<Item = &'a Clause>,
    text: &str,
    mut visit: impl FnMut(Range<usize>),
) {
    let clauses = clauses.into_iter();
    let mut clauses: Vec<_> = clauses.map(|it| (it, it.last_pattern())).collect();
    let longest = clauses.iter().map(|(clause, _)| clause.leading.len()).max();
    let longest = longest.unwrap_or_default();
    // The words before this one, as many as the longest phrase needs.
    let mut before: VecDeque<Token> = VecDeque::with_capacity(longest + 1);
    for_each_token(text, |term, range| {
        for (clause, pattern) in &mut clauses {
            if let Some(start) = phrase_start(clause, &before, &range)
                && let Some(end) = match_end(pattern, text, term, &range)
            {
                visit(start..end);
            }
        }
        if longest > 0 {
            if before.len() == longest {
                before.pop_front();
            }
            let term = term.to_owned();
            before.push_back(Token { term, range });
        }
    });
}

/// What a reader sees of a place in the source, on one line and not longer than a snippet. A place
/// that is all markup shows the rest of its line.
fn shown_part(plain: &PlainText, body: &str, place: &Range<usize>) -> Option<Range<usize>> {
    let mut shown = plain.plain_range(place);
    if plain.text[shown.clone()].trim().is_empty() {
        let end = body[place.end..].find('\n');
        let end = end.map_or(body.len(), |end| place.end + end);
        shown = plain.plain_range(&(place.start..end));
    }
    let text = &plain.text[shown.clone()];
    let start = shown.start + text.len() - text.trim_start().len();
    let line = text.trim_start().lines().next()?;
    let cut = line.char_indices().nth(2 * CONTEXT_CHARS);
    Some(start..start + cut.map_or(line.trim_end().len(), |(cut, _)| cut))
}

/// One line of a note as a reader sees it, from a few words before the part that `mark` gives, for
/// places that cut a long line at its end.
pub fn passage_near(line: &str, mark: &Range<usize>) -> (String, Range<usize>) {
    let plain = PlainText::parse(line);
    let mark = plain.plain_range(mark);
    let (text, mark) = match plain.text.is_empty() {
        true => (line, 0..0),
        false => (&*plain.text, mark),
    };
    let (start, before) = start_near(text, mark.start);
    let shift = |at: usize| at - start + before.len();
    (
        format!("{before}{}", &text[start..]),
        shift(mark.start)..shift(mark.end),
    )
}

/// Where to start to show what is at `at`, and what to put before that.
fn start_near(text: &str, at: usize) -> (usize, &'static str) {
    let mut before = text[..at].char_indices().rev();
    let Some((far, _)) = before.nth(MOST_BEFORE_MARK) else {
        return (0, "");
    };
    let mut letters = text[far..at].char_indices();
    let space = letters.find(|(_, letter)| letter.is_whitespace());
    let start = space.map_or(far, |(at, space)| far + at + space.len_utf8());
    (start, "…")
}

impl Snippet {
    /// The text from a few words before its first match, for places that cut a long line at its end.
    pub fn from_near_match(&self) -> (String, Vec<Range<usize>>) {
        let first = self.highlights.first().map_or(0, |range| range.start);
        let (start, before) = start_near(&self.text, first);
        let shift = |at: usize| at - start + before.len();
        let highlights = self.highlights.iter();
        let highlights = highlights.map(|range| shift(range.start)..shift(range.end));
        (
            format!("{before}{}", &self.text[start..]),
            highlights.collect(),
        )
    }
}

pub fn excerpt(body: &str, max_chars: usize) -> String {
    let plain = PlainText::parse(body);
    let mut text = String::new();
    for word in plain.text.split_whitespace() {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(word);
        if let Some((cut, _)) = text.char_indices().nth(max_chars) {
            let kept = text[..cut]
                .char_indices()
                .next_back()
                .map_or(0, |(last, _)| last);
            text.truncate(kept);
            text.push(ELLIPSIS);
            break;
        }
    }
    text
}

/// Where the clause starts when the word at `last` ends it. None when other words come before.
fn phrase_start(clause: &Clause, before: &VecDeque<Token>, last: &Range<usize>) -> Option<usize> {
    let first = before.len().checked_sub(clause.leading.len())?;
    let mut words = clause.leading.iter().zip(before.range(first..));
    let follows = words.all(|(term, token)| *term == token.term);
    follows.then(|| {
        before
            .get(first)
            .map_or(last.start, |token| token.range.start)
    })
}

/// A prefix match ends where the typed letters end. Other matches cover the whole word.
fn match_end(
    pattern: &mut TermPattern<'_>,
    text: &str,
    term: &str,
    range: &Range<usize>,
) -> Option<usize> {
    let end = match pattern.score(term)? {
        TermScore::Exact | TermScore::Typo(_) => range.end,
        TermScore::Prefix(_) => {
            let mut remaining = pattern.term.chars().count();
            let word = &text[range.clone()];
            let mut end = 0;
            for (offset, character) in word.char_indices() {
                let mut folded = 0;
                crate::fold::fold_char(character, |_| folded += 1);
                if remaining == 0 && folded > 0 {
                    break;
                }
                remaining = remaining.saturating_sub(folded);
                end = offset + character.len_utf8();
            }
            range.start + end
        }
    };
    Some(end)
}

fn join_overlaps(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| (range.start, range.end));
    let mut joined: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match joined.last_mut() {
            Some(last) if range.start < last.end => last.end = last.end.max(range.end),
            _ => joined.push(range),
        }
    }
    joined
}

fn context(text: &str, found: &Range<usize>) -> Range<usize> {
    let start = text[..found.start]
        .char_indices()
        .nth_back(CONTEXT_CHARS - 1)
        .map_or(0, |(offset, _)| offset);
    let end = text[found.start..]
        .char_indices()
        .nth(CONTEXT_CHARS)
        .map_or(text.len(), |(offset, _)| found.start + offset);
    start..end.max(found.end)
}

fn snippet(text: &str, window: Range<usize>, found: &[Range<usize>], line: usize) -> Snippet {
    let mut shown = String::with_capacity(window.len() + 2 * ELLIPSIS.len_utf8());
    if window.start > 0 {
        shown.push(ELLIPSIS);
    }
    let shift = shown.len();
    let line_breaks = ['\n', '\r'];
    shown.extend(
        text[window.clone()]
            .chars()
            .map(|c| if line_breaks.contains(&c) { ' ' } else { c }),
    );
    if window.end < text.len() {
        shown.push(ELLIPSIS);
    }
    let highlights = found
        .iter()
        .filter(|range| window.start <= range.start && range.end <= window.end)
        .map(|range| range.start - window.start + shift..range.end - window.start + shift)
        .collect();
    Snippet {
        line,
        text: shown,
        highlights,
    }
}
