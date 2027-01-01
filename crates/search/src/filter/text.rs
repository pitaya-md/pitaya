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

    fn places(&self, text: &str) -> Vec<Range<usize>> {
        let mut places = Vec::new();
        for_each_match([&self.clause], text, |range| places.push(range));
        if let Some(typed) = &self.spelled {
            let typed = words(typed);
            places.retain(|place| words(&text[place.clone()]) == typed);
        }
        places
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
    lines: OnceCell<Vec<Range<usize>>>,
    blocks: OnceCell<Vec<Range<usize>>>,
    sections: OnceCell<Vec<Range<usize>>>,
    tasks: OnceCell<Tasks>,
    /// `None` for a text that is too long to parse, which then has no parts but lines.
    document: OnceCell<Option<Document>>,
    cancel: &'a CancelToken,
}

#[derive(Default)]
struct Tasks {
    all: Vec<Range<usize>>,
    open: Vec<Range<usize>>,
    done: Vec<Range<usize>>,
}

impl<'a> ReadText<'a> {
    /// Answers anything once it is cancelled.
    pub fn new(source: &'a str, cancel: &'a CancelToken) -> Self {
        let properties = Frontmatter::read(source);
        let body = properties.map_or(0, |properties| properties.range().end);
        Self {
            source,
            body: body..source.len(),
            plain: OnceCell::new(),
            lines: OnceCell::new(),
            blocks: OnceCell::new(),
            sections: OnceCell::new(),
            tasks: OnceCell::new(),
            document: OnceCell::new(),
            cancel,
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
                let plain = self.plain();
                let text = &plain.text[plain.plain_range(within)];
                !words.places(text).is_empty()
            }
            TextTest::Pattern(pattern) => pattern.is_in(&self.source[within.clone()]),
            TextTest::In { part, has } => self
                .parts_within(*part, within)
                .any(|part| has.accepts(&|test| self.has_within(test, part))),
        }
    }

    /// Where the body has what the tests want.
    pub fn places<'b>(&self, tests: impl IntoIterator<Item = &'b TextTest>) -> Vec<Range<usize>> {
        let mut places = Vec::new();
        for test in tests {
            self.add_places(test, &self.body, &mut places);
        }
        places
    }

    fn add_places(&self, test: &TextTest, within: &Range<usize>, places: &mut Vec<Range<usize>>) {
        match test {
            TextTest::Words(words) => {
                let plain = self.plain();
                let shown = plain.plain_range(within);
                let found = words.places(&plain.text[shown.clone()]).into_iter();
                let found = found.map(|it| shown.start + it.start..shown.start + it.end);
                places.extend(found.map(|found| plain.source_range(&found)));
            }
            TextTest::Pattern(pattern) => {
                let found = pattern.regex.find_iter(&self.source[within.clone()]);
                let found = found.filter(|found| !found.is_empty());
                places.extend(found.map(|it| within.start + it.start()..within.start + it.end()));
            }
            TextTest::In { part, has } => {
                for part in self.parts_within(*part, within) {
                    if **has == Tree::everything() {
                        places.push(part.clone());
                    } else if has.accepts(&|test| self.has_within(test, part)) {
                        has.visit_wanted(&mut |test| self.add_places(test, part, places));
                    }
                }
            }
        }
    }

    fn plain(&self) -> &PlainText {
        self.plain.get_or_init(|| PlainText::parse(self.source))
    }

    fn parts_within(
        &self,
        part: Part,
        within: &Range<usize>,
    ) -> impl Iterator<Item = &Range<usize>> {
        let parts = self.parts(part);
        let first = parts.partition_point(|part| part.start < within.start);
        let end = within.end;
        parts[first..]
            .iter()
            .take_while(move |part| part.start <= end && !self.cancel.is_cancelled())
            .filter(move |part| part.end <= end)
    }

    /// In the order of the text, and none is in another one.
    fn parts(&self, part: Part) -> &[Range<usize>] {
        let tasks = || {
            self.tasks
                .get_or_init(|| self.document().map(tasks).unwrap_or_default())
        };
        match part {
            Part::Line => self.lines.get_or_init(|| self.lines()),
            Part::Block => self
                .blocks
                .get_or_init(|| self.document().map(blocks).unwrap_or_default()),
            Part::Section => self.sections.get_or_init(|| {
                let sections = self.document().map(|document| self.sections(document));
                sections.unwrap_or_default()
            }),
            Part::Task => &tasks().all,
            Part::OpenTask => &tasks().open,
            Part::DoneTask => &tasks().done,
        }
    }

    fn document(&self) -> Option<&Document> {
        let parse = || Document::parse(self.source).ok();
        self.document.get_or_init(parse).as_ref()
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

fn tasks(document: &Document) -> Tasks {
    let mut tasks = Tasks::default();
    for task in document.tasks() {
        let range = task.resolve(task.span);
        let state = match task.checked {
            true => &mut tasks.done,
            false => &mut tasks.open,
        };
        state.push(range.clone());
        tasks.all.push(range);
    }
    tasks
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
