//! Finding text, and what replaces it.

use crate::{
    buffer::LineEnding,
    change::{ChangeSet, EditError},
    snapshot::Snapshot,
};
use language::tr;
use regex::{Captures, Regex, RegexBuilder};
use std::{ops::Range, sync::Arc};
use unicode_segmentation::GraphemeCursor;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FindOptions {
    pub matches_case: bool,
    pub whole_words: bool,
    /// Whether what is searched for is a regular expression.
    pub is_regex: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FindError {
    #[error("{0}")]
    Invalid(String),
    #[error("{}", tr!("the expression is too large"))]
    TooLarge,
}

/// Something to search for. Cloning is cheap, and a search can run on another thread.
#[derive(Clone, Debug)]
pub struct FindQuery {
    regex: Regex,
    is_regex: bool,
}

impl FindQuery {
    /// `None` when there is nothing to search for.
    pub fn new(text: &str, options: FindOptions) -> Result<Option<Self>, FindError> {
        if text.is_empty() {
            return Ok(None);
        }
        let mut pattern = if options.is_regex {
            compile(text, options)?;
            text.to_owned()
        } else {
            regex::escape(text)
        };
        if options.whole_words {
            pattern = format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}");
        }
        Ok(Some(Self {
            regex: compile(&pattern, options)?,
            is_regex: options.is_regex,
        }))
    }

    /// The matches from `start` on, in order. They hold whole characters and are never empty.
    pub fn find(&self, text: &Snapshot, start: usize) -> Vec<Range<usize>> {
        let text = text.to_string();
        let matches = self.regex.find_iter(&text[start..]);
        let matches = matches.map(|found| found.start() + start..found.end() + start);
        matches.filter(|found| is_whole(&text, found)).collect()
    }

    /// The change that replaces `matches`, which [`find`](Self::find) found in `text`. In
    /// `replacement` for an expression, `$1` and `${name}` stand for its groups, `$&` for the match,
    /// `$$` for a dollar sign, and `\n`, `\t` and `\\` for a line break, a tab and a backslash.
    pub fn replace(
        &self,
        text: &Snapshot,
        matches: &[Range<usize>],
        replacement: &str,
        line_ending: LineEnding,
    ) -> Result<ChangeSet, EditError> {
        if !self.is_regex {
            let replacement = Arc::<str>::from(replacement);
            let edits = matches.iter();
            let edits = edits.map(|found| (found.clone(), replacement.clone()));
            return ChangeSet::new(text, edits);
        }
        let template = Template::new(replacement, self.regex.captures_len(), line_ending);
        let flat = text.to_string();
        let edits = matches.iter().filter_map(|found| {
            let captures = self.regex.captures_at(&flat, found.start)?;
            Some((found.clone(), template.fill(&captures)))
        });
        ChangeSet::new(text, edits)
    }
}

fn compile(pattern: &str, options: FindOptions) -> Result<Regex, FindError> {
    RegexBuilder::new(pattern)
        .case_insensitive(!options.matches_case)
        .multi_line(true)
        .crlf(true)
        .build()
        .map_err(|error| match error {
            regex::Error::CompiledTooBig(_) => FindError::TooLarge,
            error => {
                let message = error.to_string();
                let reason = message.lines().last().unwrap_or_default();
                FindError::Invalid(reason.trim_start_matches("error: ").to_owned())
            }
        })
}

/// Whether a range holds text and splits no character that people see as one.
fn is_whole(text: &str, range: &Range<usize>) -> bool {
    let is_boundary = |offset: usize| {
        let bytes = text.as_bytes();
        let (before, after) = (offset.checked_sub(1).map(|at| bytes[at]), bytes.get(offset));
        match (before, after) {
            (None, _) | (_, None) => true,
            (Some(before), Some(after)) if before.is_ascii() && after.is_ascii() => {
                (before, *after) != (b'\r', b'\n')
            }
            _ => GraphemeCursor::new(offset, text.len(), true)
                .is_boundary(text, 0)
                .unwrap_or(true),
        }
    };
    !range.is_empty() && is_boundary(range.start) && is_boundary(range.end)
}

/// The matches after a change, without those that it changed.
pub fn moved_matches(matches: &[Range<usize>], changes: &ChangeSet) -> Arc<[Range<usize>]> {
    let kept = matches
        .iter()
        .filter(|found| !changes.changes_inside(found));
    kept.map(|found| {
        let start = changes.map_offset(found.start, crate::Bias::Right);
        start..start + found.len()
    })
    .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Group(usize),
    Name(String),
}

/// A replacement with the places where groups of the match go.
struct Template(Vec<Part>);

impl Template {
    fn new(source: &str, groups: usize, line_ending: LineEnding) -> Self {
        let mut parts = Vec::new();
        let mut text = String::new();
        let mut rest = source;
        while let Some(next) = rest.chars().next() {
            let after = &rest[next.len_utf8()..];
            let special = match next {
                '\\' => escape(after, line_ending).map(|text| (Part::Text(text.to_owned()), 1)),
                '$' => group(after, groups),
                _ => None,
            };
            match special {
                Some((Part::Text(special), len)) => {
                    text.push_str(&special);
                    rest = &after[len..];
                }
                Some((part, len)) => {
                    parts.push(Part::Text(std::mem::take(&mut text)));
                    parts.push(part);
                    rest = &after[len..];
                }
                None => {
                    text.push(next);
                    rest = after;
                }
            }
        }
        parts.push(Part::Text(text));
        Self(parts)
    }

    fn fill(&self, captures: &Captures<'_>) -> String {
        let parts = self.0.iter().filter_map(|part| match part {
            Part::Text(text) => Some(text.as_str()),
            Part::Group(index) => captures.get(*index).map(|group| group.as_str()),
            Part::Name(name) => captures.name(name).map(|group| group.as_str()),
        });
        parts.collect()
    }
}

/// What the letter after a backslash stands for.
fn escape(rest: &str, line_ending: LineEnding) -> Option<&'static str> {
    match rest.as_bytes().first()? {
        b'n' => Some(line_ending.as_str()),
        b't' => Some("\t"),
        b'\\' => Some("\\"),
        _ => None,
    }
}

/// What follows a dollar sign, and how much of `rest` it takes. A number of two digits is a group
/// only when the expression has that many.
fn group(rest: &str, groups: usize) -> Option<(Part, usize)> {
    match rest.as_bytes().first()? {
        b'$' => Some((Part::Text("$".to_owned()), 1)),
        b'&' => Some((Part::Group(0), 1)),
        b'{' => {
            let end = rest.find('}')?;
            let name = &rest[1..end];
            let part = match name.parse() {
                Ok(index) => Part::Group(index),
                Err(_) => Part::Name(name.to_owned()),
            };
            Some((part, end + 1))
        }
        first if first.is_ascii_digit() => {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count().min(2);
            (1..=digits).rev().find_map(|len| {
                let index = rest[..len].parse().ok()?;
                (index < groups).then_some((Part::Group(index), len))
            })
        }
        _ => None,
    }
}
