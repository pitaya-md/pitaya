use std::{
    collections::{HashSet, VecDeque},
    iter,
    ops::Range,
};

use super::{
    lines::Lines,
    markdown::{changed_lines, push_lines},
};

/// More than this many pairs of lines are not compared one by one.
const PAIRS: usize = 100_000;

/// Whether a line can end in the middle of a word, because someone was typing it. Without that, a
/// word that begins like another one is a different word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LastWord {
    Whole,
    Unfinished,
}

/// The text that `ours` and `theirs` most likely started from. `is_old` tells whether a word is
/// nothing new in `theirs`, although `ours` lacks it, `is_known` whether `theirs` had a line of
/// `ours` before, and `was_ours` whether `ours` had a line of `theirs` before, or `None` to ask
/// its words. Without an answer, neither version of the lines is in the start, so that a merge shows
/// both.
pub fn common_start(
    ours: &[u8],
    theirs: &[u8],
    last: LastWord,
    is_old: impl Fn(&[u8]) -> bool,
    is_known: impl Fn(&[u8]) -> bool,
    mut was_ours: impl FnMut(&[u8]) -> Option<bool>,
) -> Vec<u8> {
    let mut start = Vec::with_capacity(ours.len());
    let mut position = 0;
    let (our_text, their_text) = (Lines::new(ours), Lines::new(theirs));
    let here: HashSet<_> = (0..our_text.len())
        .map(|number| our_text.get(number..number + 1).trim_ascii_end())
        .filter(|line| words(line).next().is_some())
        .collect();
    for (our_range, their_range) in changed_lines(ours, theirs) {
        push_lines(&mut start, our_text.get(position..our_range.start));
        position = our_range.end;
        for (our_lines, their_lines) in pairs(&our_text, our_range, &their_text, their_range, last)
        {
            // A line that is somewhere else here was not deleted.
            let is_here = our_lines.is_empty() && here.contains(their_lines.trim_ascii_end());
            if is_known(our_lines) {
                push_lines(&mut start, our_lines);
            } else if !is_here
                && was_ours(their_lines)
                    .unwrap_or_else(|| words_missing_in(our_lines, their_lines, last).all(&is_old))
            {
                push_lines(&mut start, their_lines);
            } else if is_continued(our_lines, their_lines, last) {
                push_lines(&mut start, our_lines);
            }
        }
    }
    push_lines(&mut start, our_text.get(position..our_text.len()));
    start
}

/// Puts changed lines next to the ones that they most likely come from. A line without one is
/// paired with nothing.
fn pairs<'a>(
    ours: &Lines<'a>,
    our_range: Range<usize>,
    theirs: &Lines<'a>,
    their_range: Range<usize>,
    last: LastWord,
) -> Vec<(&'a [u8], &'a [u8])> {
    if our_range.len() * their_range.len() > PAIRS {
        return vec![(ours.get(our_range), theirs.get(their_range))];
    }
    let line = |lines: &Lines<'a>, number: usize| lines.get(number..number + 1);
    let width = their_range.len() + 1;
    let mut related = vec![false; our_range.len() * width];
    let mut most = vec![0_usize; (our_range.len() + 1) * width];
    for our in (0..our_range.len()).rev() {
        for their in (0..their_range.len()).rev() {
            let our_line = line(ours, our_range.start + our);
            let their_line = line(theirs, their_range.start + their);
            let is_related = are_related(our_line, their_line, last);
            related[our * width + their] = is_related;
            let with_both = if is_related {
                most[(our + 1) * width + their + 1] + 1
            } else {
                0
            };
            most[our * width + their] = with_both
                .max(most[(our + 1) * width + their])
                .max(most[our * width + their + 1]);
        }
    }
    let mut pairs = Vec::new();
    let (mut our, mut their) = (0, 0);
    while our < our_range.len() || their < their_range.len() {
        let has_both = our < our_range.len() && their < their_range.len();
        let here = most[our * width + their];
        if has_both
            && related[our * width + their]
            && here == most[(our + 1) * width + their + 1] + 1
        {
            let their_line = line(theirs, their_range.start + their);
            pairs.push((line(ours, our_range.start + our), their_line));
            our += 1;
            their += 1;
        } else if our < our_range.len()
            && (their == their_range.len() || here == most[(our + 1) * width + their])
        {
            pairs.push((line(ours, our_range.start + our), &[][..]));
            our += 1;
        } else {
            pairs.push((&[][..], line(theirs, their_range.start + their)));
            their += 1;
        }
    }
    pairs
}

fn are_related(one: &[u8], other: &[u8], last: LastWord) -> bool {
    let is_blank = |line| words(line).next().is_none();
    is_blank(one) == is_blank(other)
        && (is_continued(one, other, last) || is_continued(other, one, last))
}

/// Whether `later` has everything that `text` has, and maybe more.
pub fn continues(later: &[u8], text: &[u8]) -> bool {
    let (lines, later_lines) = (Lines::new(text), Lines::new(later));
    changed_lines(text, later)
        .into_iter()
        .flat_map(|(old, new)| pairs(&lines, old, &later_lines, new, LastWord::Unfinished))
        .all(|(old, new)| is_continued(old, new, LastWord::Unfinished))
}

/// Whether two texts lack the same words of the one that they come from.
pub(super) fn have_lost_the_same(text: &[u8], one: &[u8], other: &[u8], last: LastWord) -> bool {
    words_missing_in(one, text, last).eq(words_missing_in(other, text, last))
}

/// Compares word by word.
fn is_continued(text: &[u8], later: &[u8], last: LastWord) -> bool {
    words_missing_in(later, text, last).next().is_none()
}

/// The words of `text` that `later` does not have, in the same order.
fn words_missing_in<'a>(
    later: &'a [u8],
    text: &'a [u8],
    last: LastWord,
) -> impl Iterator<Item = &'a [u8]> {
    let mut rest = words(later).collect::<VecDeque<_>>();
    let mut words = words(text).peekable();
    iter::from_fn(move || {
        loop {
            let word = words.next()?;
            let is_last = last == LastWord::Unfinished && words.peek().is_none();
            let is_there = |other: &&[u8]| *other == word || (is_last && other.starts_with(word));
            let Some(index) = rest.iter().position(is_there) else {
                return Some(word);
            };
            rest.drain(..=index);
        }
    })
}

/// The parts of a text between spaces and line breaks.
pub fn words(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(u8::is_ascii_whitespace)
        .filter(|word| !word.is_empty())
}
