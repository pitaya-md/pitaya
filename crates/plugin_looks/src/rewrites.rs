//! Finds what a plugin changed in a text that it gave back whole, so that the rest of the text
//! stays text of the note: it wraps, and the caret moves through it.

use std::{ops::Range, time::Duration};

use plugin_host::TextRun;
use similar::{ChangeTag, TextDiff};

/// After this the differences are found less exactly.
const PATIENCE: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Rewrite {
    /// These runs show in place of the text.
    Runs(Vec<TextRun>),
    /// The text stays and gets these classes.
    ClassName(String),
}

/// A part of the text and what shows there instead.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

/// The places in `text` where `runs` show something else, in order. A run that is a link or code
/// changes as a whole.
pub(crate) fn rewrites(text: &str, runs: &[TextRun]) -> Vec<(Range<usize>, Rewrite)> {
    let new: String = runs.iter().map(|run| run.text.as_str()).collect();
    let words = words(text, &new);
    let mut end = 0;
    let runs: Vec<_> = runs
        .iter()
        .map(|run| {
            let start = end;
            end += run.text.len();
            (start..end, run)
        })
        .collect();
    let changes = changes(&words, &runs);

    let mut rewrites = Vec::new();
    for change in &changes {
        let parts = runs.iter().filter_map(|(range, run)| {
            let start = range.start.max(change.new.start);
            let end = range.end.min(change.new.end);
            (start < end).then(|| TextRun {
                text: new[start..end].to_owned(),
                ..(*run).clone()
            })
        });
        let (range, parts) = without_same_ends(text, change.old.clone(), parts.collect());
        rewrites.push((range, Rewrite::Runs(parts)));
    }
    for (range, run) in &runs {
        let Some(name) = &run.class_name else {
            continue;
        };
        if !changes.iter().any(|change| overlap(&change.new, range)) {
            let old = old_range(&words, range);
            rewrites.push((old, Rewrite::ClassName(name.clone())));
        }
    }
    rewrites.sort_by_key(|(range, _)| range.start);
    rewrites
}

/// Leaves text around a link or a class, such as a comma, to the note.
fn without_same_ends(
    text: &str,
    mut range: Range<usize>,
    mut runs: Vec<TextRun>,
) -> (Range<usize>, Vec<TextRun>) {
    let same = |run: Option<&TextRun>, is_at: fn(&str, &str) -> bool, range: &Range<usize>| {
        run.filter(|run| {
            is_plain(run) && run.text.len() < range.len() && is_at(&text[range.clone()], &run.text)
        })
        .map(|run| run.text.len())
    };
    if runs.len() > 1
        && let Some(length) = same(runs.first(), |text, run| text.starts_with(run), &range)
    {
        range.start += length;
        runs.remove(0);
    }
    if runs.len() > 1
        && let Some(length) = same(runs.last(), |text, run| text.ends_with(run), &range)
    {
        range.end -= length;
        runs.pop();
    }
    (range, runs)
}

pub(crate) fn is_plain(run: &TextRun) -> bool {
    run.class_name.is_none() && run.href.is_none() && !run.is_code
}

/// The words of both texts side by side. The `bool` says whether one is the same in both.
fn words(old: &str, new: &str) -> Vec<(Change, bool)> {
    let diff = TextDiff::configure().timeout(PATIENCE).diff_words(old, new);
    let (mut old, mut new) = (0, 0);
    diff.iter_all_changes()
        .map(|word| {
            let start = (old, new);
            let length = word.value().len();
            if word.tag() != ChangeTag::Insert {
                old += length;
            }
            if word.tag() != ChangeTag::Delete {
                new += length;
            }
            let change = Change {
                old: start.0..old,
                new: start.1..new,
            };
            (change, word.tag() == ChangeTag::Equal)
        })
        .collect()
}

fn changes(words: &[(Change, bool)], runs: &[(Range<usize>, &TextRun)]) -> Vec<Change> {
    let mut changes = Vec::new();
    for group in words.chunk_by(|(_, one), (_, other)| one == other) {
        let (Some((first, false)), Some((last, _))) = (group.first(), group.last()) else {
            continue;
        };
        let mut change = Change {
            old: first.old.start..last.old.end,
            new: first.new.start..last.new.end,
        };
        // Only text of the note can be replaced, so an addition takes a word next to it.
        if change.old.is_empty() {
            let after = words
                .iter()
                .find(|(it, _)| it.old.start == change.old.end && !it.old.is_empty());
            let before = words
                .iter()
                .rfind(|(it, _)| it.old.end == change.old.start && !it.old.is_empty());
            let Some((neighbor, _)) = after.or(before) else {
                continue;
            };
            change = joined(&change, neighbor);
        }
        changes.push(change);
    }
    let mut changes = merged(changes);
    let whole = runs.iter().filter(|(range, run)| {
        let is_split = || changes.iter().any(|change| overlap(&change.new, range));
        run.href.is_some() || run.is_code || (run.class_name.is_some() && is_split())
    });
    let whole: Vec<_> = whole
        .map(|(range, _)| Change {
            old: old_range(words, range),
            new: range.clone(),
        })
        .collect();
    changes.extend(whole);
    merged(changes)
}

/// The part of the old text that shows as `new`, with whole words where they differ.
fn old_range(words: &[(Change, bool)], new: &Range<usize>) -> Range<usize> {
    let mut old: Option<Range<usize>> = None;
    for (word, is_same) in words.iter().filter(|(word, _)| overlap(&word.new, new)) {
        let mut part = word.old.clone();
        if *is_same {
            part.start += new.start.saturating_sub(word.new.start);
            part.end -= word.new.end.saturating_sub(new.end);
        }
        old = Some(old.map_or(part.clone(), |old| old.start..part.end));
    }
    old.unwrap_or_default()
}

fn overlap(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start < other.end && other.start < one.end
}

fn joined(one: &Change, other: &Change) -> Change {
    let join = |one: &Range<usize>, other: &Range<usize>| {
        one.start.min(other.start)..one.end.max(other.end)
    };
    Change {
        old: join(&one.old, &other.old),
        new: join(&one.new, &other.new),
    }
}

/// Makes one of those that touch.
fn merged(mut changes: Vec<Change>) -> Vec<Change> {
    changes.sort_by_key(|change| (change.old.start, change.new.start));
    let mut merged: Vec<Change> = Vec::new();
    for change in changes {
        match merged.last_mut() {
            Some(last) if change.old.start <= last.old.end || change.new.start <= last.new.end => {
                *last = joined(last, &change);
            }
            _ => merged.push(change),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn run(text: &str) -> TextRun {
        TextRun {
            text: text.to_owned(),
            class_name: None,
            href: None,
            is_code: false,
        }
    }

    fn class(text: &str) -> TextRun {
        TextRun {
            class_name: Some("a".to_owned()),
            ..run(text)
        }
    }

    fn link(text: &str) -> TextRun {
        TextRun {
            href: Some("https://i.example".to_owned()),
            ..run(text)
        }
    }

    #[test]
    fn only_what_a_rule_changes_leaves_the_text() {
        let runs = |runs: &[TextRun]| Rewrite::Runs(runs.to_vec());
        let name = || Rewrite::ClassName("a".to_owned());
        assert_eq!(rewrites("é same", &[run("é same")]), []);
        assert_eq!(rewrites("é gone", &[]), [(0..7, runs(&[]))]);
        assert_eq!(
            rewrites(
                "é is APP-1 now",
                &[run("é is "), link("APP-1"), run(" now")]
            ),
            [(6..11, runs(&[link("APP-1")]))]
        );
        assert_eq!(
            rewrites("(#1), so", &[run("("), link("Issue #1"), run("), so")]),
            [(1..3, runs(&[link("Issue #1")]))]
        );
        assert_eq!(
            rewrites("(APP-1) in", &[run("("), class("APP-1"), run(") in")]),
            [(1..6, name())]
        );
        assert_eq!(
            rewrites(
                "see #1 a -> b",
                &[run("see "), link("Issue #1"), run(" a → b")]
            ),
            [
                (4..6, runs(&[link("Issue #1")])),
                (9..11, runs(&[run("→")])),
            ]
        );
        assert_eq!(
            rewrites("fix this", &[class("! "), run("fix this")]),
            [(0..3, runs(&[class("! "), run("fix")]))]
        );
        assert_eq!(
            rewrites("one two three", &[class("one 2 three")]),
            [(0..13, runs(&[class("one 2 three")]))]
        );
    }
}
