use std::ops::Range;

use markdown::Document;
use text::Snapshot;

use crate::is_verbatim;

const LONGEST_COMMAND: usize = 64;

/// A note while somebody types in it.
#[derive(Clone, Debug)]
pub struct Typed {
    text: Snapshot,
    caret: usize,
    line_start: usize,
    before: String,
    document: Option<Document>,
}

/// A link in double brackets that is not finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenWikiLink {
    /// The brackets and the text up to the caret, and the closing brackets when they follow it.
    pub range: Range<usize>,
    /// The text between the opening brackets and the caret.
    pub target: String,
}

impl Typed {
    /// `document` is the parsed `text`. Without it, code counts as text.
    pub fn new(text: Snapshot, caret: usize, document: Option<Document>) -> Self {
        let line_start = text.line_range(text.row_at(caret)).start;
        Self {
            before: text.slice(line_start..caret).into_owned(),
            text,
            caret,
            line_start,
            document,
        }
    }

    pub fn text(&self) -> &Snapshot {
        &self.text
    }

    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The text of the line up to the caret.
    pub fn before(&self) -> &str {
        &self.before
    }

    /// Whether the caret is where Markdown means nothing, as in code.
    pub fn is_verbatim(&self) -> bool {
        let document = self.document.as_ref();
        document.is_some_and(|document| is_verbatim(document, self.caret))
    }

    /// The word that starts with `trigger` and ends at the caret, with the trigger. `is_part` tells
    /// which characters can follow the trigger. `None` inside another word and in code.
    pub fn word(&self, trigger: char, is_part: impl Fn(char) -> bool) -> Option<Range<usize>> {
        let query = self.before.trim_end_matches(is_part);
        let outside = query.strip_suffix(trigger)?;
        let is_start = outside.chars().next_back().is_none_or(char::is_whitespace);
        let range = self.line_start + outside.len()..self.caret;
        (is_start && !self.is_verbatim()).then_some(range)
    }

    /// What follows `/` at the start of a word, with the slash.
    pub fn command(&self) -> Option<Range<usize>> {
        let is_part = |part: char| !part.is_whitespace() && !matches!(part, '/' | '[' | ']');
        self.word('/', is_part)
            .filter(|range| range.len() <= LONGEST_COMMAND)
    }

    /// A tag with at least one character, with the `#`.
    pub fn tag(&self) -> Option<Range<usize>> {
        let is_part = |part: char| part.is_alphanumeric() || matches!(part, '-' | '_' | '/');
        self.word('#', is_part).filter(|range| range.len() > 1)
    }

    /// The link in double brackets that the caret is in.
    pub fn wiki_link(&self) -> Option<OpenWikiLink> {
        let (outside, target) = self.before.rsplit_once("[[")?;
        if target.contains("]]") || self.is_verbatim() {
            return None;
        }
        let line = self.text.line_range(self.text.row_at(self.caret));
        let is_closed = self.text.slice(self.caret..line.end).starts_with("]]");
        let end = if is_closed {
            self.caret + 2
        } else {
            self.caret
        };
        Some(OpenWikiLink {
            range: self.line_start + outside.len()..end,
            target: target.to_owned(),
        })
    }
}
