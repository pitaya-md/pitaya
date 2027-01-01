use std::{cell::OnceCell, ops::Range, sync::Arc};

use markdown::{Block, BlockKind, Document, Frontmatter, Section};
use regex::{Regex, RegexBuilder};
use rustc_hash::FxHashSet;

use super::{Having, tree::Tree};
use crate::{
    cancel::{CancelToken, Cancelled},
    fold::fold,
    matches::for_each_match,
    phrase::scan_phrase,
    plain_text::PlainText,
    query::Clause,
    snapshot::{Snapshot, scan_term},
    tokens::for_each_token,
};

pub(super) type Notes = FxHashSet<Arc<str>>;

/// Whether capital letters and accents count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Spelling {
    Any,
    Exact,
}

/// Something that the text of a note, or a part of it, has to have.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum TextTest {
    Words(Words),
    Pattern(Pattern),
    /// One of these parts has it.
    In {
        part: Part,
        has: Box<Tree<Self>>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Line,
    /// A paragraph, a heading, an item of a list, a quote, a table and so on.
    Block,
    /// What is between two headings, with the first of them.
    Section,
    Task,
    OpenTask,
    DoneTask,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Words {
    pub clause: Clause,
    /// As they have to be spelled. `None` when that does not matter.
    pub spelled: Option<String>,
}

/// A regular expression. `^` and `$` are the ends of a line.
#[derive(Clone, Debug)]
pub(super) struct Pattern {
    regex: Regex,
    spelling: Spelling,
}

impl PartialEq for Pattern {
    fn eq(&self, other: &Self) -> bool {
        self.regex.as_str() == other.regex.as_str() && self.spelling == other.spelling
    }
}

impl Pattern {
    pub fn new(pattern: &str, spelling: Spelling) -> Result<Self, regex::Error> {
        let regex = RegexBuilder::new(pattern)
            .case_insensitive(spelling == Spelling::Any)
            .multi_line(true)
            .crlf(true)
            .build()?;
        Ok(Self { regex, spelling })
    }

    pub fn is_in(&self, text: &str) -> bool {
        self.regex.is_match(text)
    }
}

impl Words {
    /// The notes that the index has with these words in any spelling.
    pub fn notes(
        &self,
        only_body: bool,
        index: &Snapshot,
        cancel: &CancelToken,
    ) -> Result<Notes, Cancelled> {
        let mut found = FxHashSet::default();
        for view in index.segments() {
            cancel.check()?;
            let segment = &view.segment;
            let mut sink = Having {
                only_body,
                notes: vec![false; segment.notes.len()],
            };
            if self.clause.leading.is_empty() {
                scan_term(segment, &self.clause, &mut sink, cancel)?;
            } else {
                scan_phrase(segment, &self.clause, &mut sink, cancel)?;
            }
            let notes = segment.notes.iter().zip(sink.notes).zip(0..);
            let notes = notes.filter(|((_, has), index)| *has && view.is_live(*index));
            found.extend(notes.map(|((note, _), _)| Arc::clone(&note.id)));
        }
        Ok(found)
    }

    fn are_in(&self, text: &str) -> bool {
        let mut is_found = false;
        for_each_match([&self.clause], text, |range| {
            let is_spelled = |typed: &String| words(typed).eq(&words(&text[range]));
            is_found = is_found || self.spelled.as_ref().is_none_or(is_spelled);
        });
        is_found
    }
}

fn words(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for_each_token(text, |_, range| words.push(&text[range]));
    words
}

impl TextTest {
    /// The notes that can have it, or `None` when the index cannot tell.
    pub fn candidates(
        &self,
        only_body: bool,
        index: &Snapshot,
        cancel: &CancelToken,
    ) -> Result<Option<Notes>, Cancelled> {
        match self {
            Self::Words(words) => words.notes(only_body, index, cancel).map(Some),
            Self::Pattern(_) => Ok(None),
            Self::In { has, .. } => candidates(has, index, cancel),
        }
    }
}

fn candidates(
    tree: &Tree<TextTest>,
    index: &Snapshot,
    cancel: &CancelToken,
) -> Result<Option<Notes>, Cancelled> {
    Ok(match tree {
        Tree::Not(_) => None,
        Tree::Test(test) => test.candidates(true, index, cancel)?,
        Tree::All(parts) => {
            let mut common: Option<Notes> = None;
            for part in parts {
                let Some(notes) = candidates(part, index, cancel)? else {
                    continue;
                };
                match &mut common {
                    Some(common) => common.retain(|note| notes.contains(note)),
                    None => common = Some(notes),
                }
            }
            common
        }
        Tree::Any(parts) => {
            let mut found = Notes::default();
            for part in parts {
                let Some(notes) = candidates(part, index, cancel)? else {
                    return Ok(None);
                };
                found.extend(notes);
            }
            Some(found)
        }
    })
}

/// The text of a note, cut into parts when a test asks for them.
pub(super) struct ReadText<'a> {
    source: &'a str,
    /// After the properties.
    body: Range<usize>,
    plain: OnceCell<PlainText>,
    /// `None` for a text that is too long to parse, which then has no parts but lines.
    document: OnceCell<Option<Document>>,
}

impl<'a> ReadText<'a> {
    pub fn new(source: &'a str) -> Self {
        let properties = Frontmatter::read(source);
        let body = properties.map_or(0, |properties| properties.range().end);
        Self {
            source,
            body: body..source.len(),
            plain: OnceCell::new(),
            document: OnceCell::new(),
        }
    }

    pub fn has(&self, test: &TextTest, only_body: bool) -> bool {
        let within = match only_body {
            true => self.body.clone(),
            false => 0..self.source.len(),
        };
        self.has_within(test, &within)
    }

    fn has_within(&self, test: &TextTest, within: &Range<usize>) -> bool {
        match test {
            TextTest::Words(words) => {
                let plain = self.plain.get_or_init(|| PlainText::parse(self.source));
                words.are_in(&plain.text[plain.plain_range(within)])
            }
            TextTest::Pattern(pattern) => pattern.is_in(&self.source[within.clone()]),
            TextTest::In { part, has } => self.parts(*part).iter().any(|part| {
                within.start <= part.start
                    && part.end <= within.end
                    && has.accepts(&|test| self.has_within(test, part))
            }),
        }
    }

    fn parts(&self, part: Part) -> Vec<Range<usize>> {
        if let Part::Line = part {
            return self.lines();
        }
        let document = self
            .document
            .get_or_init(|| Document::parse(self.source).ok());
        let Some(document) = document else {
            return Vec::new();
        };
        match part {
            Part::Line => self.lines(),
            Part::Block => blocks(document),
            Part::Section => self.sections(document),
            Part::Task => tasks(document, |_| true),
            Part::OpenTask => tasks(document, |is_done| !is_done),
            Part::DoneTask => tasks(document, |is_done| is_done),
        }
    }

    fn lines(&self) -> Vec<Range<usize>> {
        let mut start = self.body.start;
        let lines = self.source[self.body.clone()].split_inclusive('\n');
        lines
            .map(|line| {
                let text = start..start + line.trim_end_matches(['\n', '\r']).len();
                start += line.len();
                text
            })
            .collect()
    }

    fn sections(&self, document: &Document) -> Vec<Range<usize>> {
        let headings = document.headings();
        let headings = headings.map(|heading| heading.resolve(heading.span).start);
        let mut starts = vec![self.body.start];
        starts.extend(headings);
        let ends = starts[1..].iter().copied().chain([self.body.end]);
        let sections = starts.iter().copied().zip(ends);
        sections.map(|(start, end)| start..end).collect()
    }
}

fn tasks(document: &Document, accept: impl Fn(bool) -> bool) -> Vec<Range<usize>> {
    let tasks = document.tasks().filter(|task| accept(task.checked));
    tasks.map(|task| task.resolve(task.span)).collect()
}

fn blocks(document: &Document) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            push_blocks(section, block, &mut found);
        }
    }
    found
}

fn push_blocks(section: Section<'_>, block: &Block, found: &mut Vec<Range<usize>>) {
    match &block.kind {
        BlockKind::List(_) | BlockKind::Conflict(_) => {
            for (section, child) in section.children(block) {
                push_blocks(section, child, found);
            }
        }
        _ => found.push(section.resolve(block.span)),
    }
}

/// What a name or a value has to have.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Matcher {
    Folded(String),
    Exact(String),
    Pattern(Pattern),
}

impl Matcher {
    pub fn new(text: &str, spelling: Spelling) -> Self {
        match spelling {
            Spelling::Any => Self::Folded(fold(text)),
            Spelling::Exact => Self::Exact(text.to_owned()),
        }
    }

    pub fn is_in(&self, text: &str) -> bool {
        match self {
            Self::Folded(wanted) => fold(text).contains(wanted),
            Self::Exact(wanted) => text.contains(wanted),
            Self::Pattern(pattern) => pattern.is_in(text),
        }
    }

    pub fn is(&self, text: &str) -> bool {
        match self {
            Self::Folded(wanted) => fold(text) == *wanted,
            Self::Exact(wanted) => text == wanted,
            Self::Pattern(pattern) => pattern.is_in(text),
        }
    }

    /// Whether a tag is the wanted one or one below it.
    pub fn has_tag(&self, tag: &str) -> bool {
        let is_within = |tag: &str, wanted: &str| {
            let below = tag.strip_prefix(wanted);
            below.is_some_and(|below| below.is_empty() || below.starts_with('/'))
        };
        match self {
            Self::Folded(wanted) => is_within(&fold(tag), wanted),
            Self::Exact(wanted) => is_within(tag, wanted),
            Self::Pattern(pattern) => pattern.is_in(tag),
        }
    }
}
