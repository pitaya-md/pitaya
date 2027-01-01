use std::{borrow::Cow, cmp::Ordering, sync::Arc};

use rustc_hash::FxHashSet;

use crate::{
    cancel::{CancelToken, Cancelled},
    fold::fold,
    phrase::scan_phrase,
    query::{Clause, TermMatch},
    segment::Field,
    snapshot::{PostingSink, Snapshot, scan_term},
};

/// Deeper groups are read as if their parentheses were not there, so that no text that someone
/// pastes can fill the stack.
const MOST_NESTED: usize = 32;

/// Says which files to keep: words that all have to be there, `"exact phrases"`, `OR`, `-` for what
/// must not be there, groups in parentheses, `file:`, `path:`, `content:` and `tag:`, and
/// `[property]` or `[property:value]`.
///
/// A [`Query`](crate::Query) ranks notes that come close. A filter has no ranks and forgives no
/// typos, because it also has to tell what to leave out.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter(Expression);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FilterError {
    #[error("“{0}” is not supported here")]
    Unsupported(&'static str),
}

/// A file as a filter sees it, apart from the text, which the index has.
pub trait Subject {
    /// Relative to the vault, with `/` separators. The index knows a note by it.
    fn path(&self) -> &str;

    /// Without `#`.
    fn tags(&self) -> impl Iterator<Item = &str>;

    /// The values of a property, with any case of its name. `None` when the file does not have it,
    /// and nothing in the list when it has no value.
    fn property(&self, name: &str) -> Option<Vec<Cow<'_, str>>>;
}

/// A filter with the notes that have its words, as of one snapshot of the index.
#[derive(Clone, Debug)]
pub struct PreparedFilter {
    filter: Prepared,
    /// Folded, without those that must not be there.
    tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Expression {
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
    Text(TextTest),
    Name(NameTest),
    Property { name: String, value: ValueTest },
}

#[derive(Clone, Debug)]
enum Prepared {
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
    Text {
        notes: FxHashSet<Arc<str>>,
        /// Part of the name of a file, which the index may not have.
        name: Option<String>,
    },
    Name(NameTest),
    Property {
        name: String,
        value: ValueTest,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct TextTest {
    clause: Clause,
    /// Leaves out the title, the tags and the properties.
    only_body: bool,
    /// Folded.
    text: String,
}

/// The texts are folded.
#[derive(Clone, Debug, PartialEq, Eq)]
enum NameTest {
    File(String),
    Path(String),
    Tag(String),
}

/// The texts are folded.
#[derive(Clone, Debug, PartialEq)]
enum ValueTest {
    Exists,
    Empty,
    Contains(String),
    Is(String),
    Compares {
        with: String,
        order: Ordering,
        or_equal: bool,
    },
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
}

/// Keeps everything.
impl Default for Filter {
    fn default() -> Self {
        Self(Expression::All(Vec::new()))
    }
}

impl Filter {
    /// Reads what somebody is still typing: what is not finished asks for nothing yet.
    pub fn parse(raw: &str) -> Result<Self, FilterError> {
        let mut parser = Parser {
            rest: raw,
            depth: 0,
        };
        let mut parts = Vec::new();
        while !parser.rest.is_empty() {
            parts.extend(parser.any(Scope::Everything)?);
            // Only a parenthesis that closes nothing is left.
            parser.skip(')');
        }
        Ok(Self(all(parts)))
    }

    /// Whether it keeps every file.
    pub fn is_empty(&self) -> bool {
        matches!(&self.0, Expression::All(parts) if parts.is_empty())
    }

    /// Looks the words up. Runs on the calling thread, so call it from a background one.
    pub fn prepare(
        &self,
        index: &Snapshot,
        cancel: &CancelToken,
    ) -> Result<PreparedFilter, Cancelled> {
        let mut tags = Vec::new();
        self.0.tags(&mut tags);
        Ok(PreparedFilter {
            filter: self.0.prepare(index, cancel)?,
            tags,
        })
    }
}

impl PreparedFilter {
    pub fn accepts(&self, file: &impl Subject) -> bool {
        self.filter.accepts(file)
    }

    /// Whether a tag is one that the filter asks for, or the filter asks for none.
    pub fn shows_tag(&self, tag: &str) -> bool {
        self.tags.is_empty() || self.tags.iter().any(|wanted| is_within(tag, wanted))
    }
}

/// Whether a tag is the wanted one, which is folded, or one below it.
fn is_within(tag: &str, wanted: &str) -> bool {
    let tag = fold(tag);
    let below = tag.strip_prefix(wanted);
    below.is_some_and(|below| below.is_empty() || below.starts_with('/'))
}

impl Expression {
    fn tags(&self, tags: &mut Vec<String>) {
        match self {
            Self::All(parts) | Self::Any(parts) => parts.iter().for_each(|part| part.tags(tags)),
            Self::Name(NameTest::Tag(tag)) => tags.push(tag.clone()),
            Self::Name(_) | Self::Not(_) | Self::Text(_) | Self::Property { .. } => {}
        }
    }

    fn prepare(&self, index: &Snapshot, cancel: &CancelToken) -> Result<Prepared, Cancelled> {
        let each = |parts: &[Self]| -> Result<Vec<_>, _> {
            let parts = parts.iter();
            parts.map(|part| part.prepare(index, cancel)).collect()
        };
        Ok(match self {
            Self::All(parts) => Prepared::All(each(parts)?),
            Self::Any(parts) => Prepared::Any(each(parts)?),
            Self::Not(part) => Prepared::Not(Box::new(part.prepare(index, cancel)?)),
            Self::Text(test) => Prepared::Text {
                notes: test.notes(index, cancel)?,
                name: (!test.only_body).then(|| test.text.clone()),
            },
            Self::Name(test) => Prepared::Name(test.clone()),
            Self::Property { name, value } => Prepared::Property {
                name: name.clone(),
                value: value.clone(),
            },
        })
    }
}

impl Prepared {
    fn accepts(&self, file: &impl Subject) -> bool {
        match self {
            Self::All(parts) => parts.iter().all(|part| part.accepts(file)),
            Self::Any(parts) => parts.iter().any(|part| part.accepts(file)),
            Self::Not(part) => !part.accepts(file),
            Self::Text { notes, name } => {
                let is_named = |name: &String| fold(file_name(file.path())).contains(name);
                notes.contains(file.path()) || name.as_ref().is_some_and(is_named)
            }
            Self::Name(NameTest::File(text)) => fold(file_name(file.path())).contains(text),
            Self::Name(NameTest::Path(text)) => fold(file.path()).contains(text),
            Self::Name(NameTest::Tag(wanted)) => file.tags().any(|tag| is_within(tag, wanted)),
            Self::Property { name, value } => file.property(name).is_some_and(|values| {
                let values: Vec<_> = values.iter().map(|value| fold(value)).collect();
                value.accepts(&values)
            }),
        }
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

impl TextTest {
    fn notes(
        &self,
        index: &Snapshot,
        cancel: &CancelToken,
    ) -> Result<FxHashSet<Arc<str>>, Cancelled> {
        let mut found = FxHashSet::default();
        for view in index.segments() {
            cancel.check()?;
            let segment = &view.segment;
            let mut sink = Having {
                only_body: self.only_body,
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
}

struct Having {
    only_body: bool,
    notes: Vec<bool>,
}

impl PostingSink for Having {
    fn add(&mut self, field: usize, note: u32, _: u32, _: f32) {
        if self.only_body && field != Field::Body as usize {
            return;
        }
        if let Some(has) = self.notes.get_mut(note as usize) {
            *has = true;
        }
    }
}

impl ValueTest {
    fn accepts(&self, values: &[String]) -> bool {
        match self {
            Self::Exists => true,
            Self::Empty => values.iter().all(String::is_empty),
            Self::Contains(text) => values.iter().any(|value| value.contains(text)),
            Self::Is(text) => values.contains(text),
            Self::Compares {
                with,
                order,
                or_equal,
            } => values.iter().any(|value| {
                compare(value, with)
                    .is_some_and(|found| found == *order || *or_equal && found == Ordering::Equal)
            }),
            Self::All(parts) => parts.iter().all(|part| part.accepts(values)),
            Self::Any(parts) => parts.iter().any(|part| part.accepts(values)),
            Self::Not(part) => !part.accepts(values),
        }
    }
}

/// Numbers by their size, and everything else, such as dates, by its letters. A number and a text
/// have no order.
fn compare(left: &str, right: &str) -> Option<Ordering> {
    match (left.parse::<f64>(), right.parse::<f64>()) {
        (Ok(left), Ok(right)) => left.partial_cmp(&right),
        (Err(_), Err(_)) if !left.is_empty() => Some(left.cmp(right)),
        _ => None,
    }
}

/// What a word is compared with.
#[derive(Clone, Copy)]
enum Scope {
    Everything,
    Content,
    File,
    Path,
    Tag,
}

enum Operator {
    Scope(Scope),
    Unsupported(&'static str),
}

const OPERATORS: [(&str, Operator); 12] = [
    ("file", Operator::Scope(Scope::File)),
    ("path", Operator::Scope(Scope::Path)),
    ("content", Operator::Scope(Scope::Content)),
    ("tag", Operator::Scope(Scope::Tag)),
    ("match-case", Operator::Unsupported("match-case:")),
    ("ignore-case", Operator::Unsupported("ignore-case:")),
    ("line", Operator::Unsupported("line:")),
    ("block", Operator::Unsupported("block:")),
    ("section", Operator::Unsupported("section:")),
    ("task", Operator::Unsupported("task:")),
    ("task-todo", Operator::Unsupported("task-todo:")),
    ("task-done", Operator::Unsupported("task-done:")),
];

struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

struct Word<'a> {
    text: Cow<'a, str>,
    is_quoted: bool,
    /// A quote that is still open may end in the middle of a word.
    is_open: bool,
}

impl<'a> Parser<'a> {
    fn skip(&mut self, character: char) -> bool {
        let rest = self.rest.trim_start().strip_prefix(character);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn skip_or(&mut self) -> bool {
        let rest = self.rest.trim_start().strip_prefix("OR");
        let rest = rest.filter(|rest| !rest.starts_with(|next| !ends_word(next)));
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn is_at_end(&self) -> bool {
        let rest = self.rest.trim_start();
        rest.is_empty() || rest.starts_with([')', ']'])
    }

    /// Alternatives up to the end or to a closing parenthesis.
    fn any(&mut self, scope: Scope) -> Result<Option<Expression>, FilterError> {
        let mut alternatives = Vec::new();
        let mut parts = Vec::new();
        loop {
            self.rest = self.rest.trim_start();
            if self.skip_or() {
                alternatives.extend(some_of(&mut parts));
            } else if self.rest.is_empty() || self.rest.starts_with(')') {
                break;
            } else {
                parts.extend(self.part(scope)?);
            }
        }
        alternatives.extend(some_of(&mut parts));
        Ok(match alternatives.len() {
            0 | 1 => alternatives.pop(),
            _ => Some(Expression::Any(alternatives)),
        })
    }

    fn part(&mut self, scope: Scope) -> Result<Option<Expression>, FilterError> {
        let is_excluded = self.minuses();
        self.depth += 1;
        let part = self.positive_part(scope);
        self.depth -= 1;
        let part = part?;
        Ok(match part {
            Some(part) if is_excluded => Some(Expression::Not(Box::new(part))),
            part => part,
        })
    }

    /// Two of them cancel each other.
    fn minuses(&mut self) -> bool {
        let rest = self.rest.trim_start_matches('-');
        let count = self.rest.len() - rest.len();
        self.rest = rest;
        count % 2 == 1
    }

    fn positive_part(&mut self, scope: Scope) -> Result<Option<Expression>, FilterError> {
        let is_deep = self.depth > MOST_NESTED;
        if let Some(rest) = self.rest.strip_prefix('(') {
            self.rest = rest;
            if is_deep {
                return Ok(None);
            }
            let group = self.any(scope)?;
            self.skip(')');
            return Ok(group);
        }
        if let Some(rest) = self.rest.strip_prefix('[') {
            self.rest = rest;
            return self.property();
        }
        if let Some(operator) = self.operator() {
            return match operator {
                Operator::Unsupported(name) => Err(FilterError::Unsupported(name)),
                Operator::Scope(_)
                    if is_deep
                        || self.is_at_end()
                        || self.rest.starts_with(char::is_whitespace) =>
                {
                    Ok(None)
                }
                Operator::Scope(scope) => self.part(*scope),
            };
        }
        if matches!(scope, Scope::Everything | Scope::Content) {
            self.refuse_regex()?;
        }
        Ok(self.word(ends_word).and_then(|word| leaf(&word, scope)))
    }

    /// A path has slashes too, so a word has to begin and end with one.
    fn refuse_regex(&self) -> Result<(), FilterError> {
        let pattern = self.rest.strip_prefix('/');
        let is_regex = pattern.is_some_and(|pattern| {
            pattern.match_indices('/').any(|(end, _)| {
                let next = pattern[end + 1..].chars().next();
                end > 0 && !pattern[..end].ends_with('\\') && next.is_none_or(ends_word)
            })
        });
        match is_regex {
            true => Err(FilterError::Unsupported("/regular expression/")),
            false => Ok(()),
        }
    }

    fn operator(&mut self) -> Option<&'static Operator> {
        let (name, rest) = self.rest.split_once(':')?;
        let (_, operator) = OPERATORS
            .iter()
            .find(|(known, _)| name.eq_ignore_ascii_case(known))?;
        self.rest = rest;
        Some(operator)
    }

    /// Takes at least one character, so that the parser always moves on.
    fn word(&mut self, ends: impl Fn(char) -> bool) -> Option<Word<'a>> {
        if let Some(typed) = self.rest.strip_prefix('"') {
            let (text, end) = quoted(typed);
            self.rest = end.map_or("", |end| &typed[end + 1..]);
            return Some(Word {
                text,
                is_quoted: true,
                is_open: end.is_none(),
            });
        }
        let first = self.rest.chars().next()?.len_utf8();
        let length = self.rest[first..].find(ends);
        let (text, rest) = self
            .rest
            .split_at(length.map_or(self.rest.len(), |length| first + length));
        self.rest = rest;
        Some(Word {
            text: text.into(),
            is_quoted: false,
            is_open: false,
        })
    }

    /// What follows a `[`, with the `]`.
    fn property(&mut self) -> Result<Option<Expression>, FilterError> {
        self.rest = self.rest.trim_start();
        let ends = |character| matches!(character, ':' | ']');
        let name = match self.rest.starts_with(ends) {
            true => None,
            false => self.word(ends),
        };
        let value = match self.skip(':') {
            true => self.any_value()?,
            false => None,
        };
        let end = self.rest.find(']');
        self.rest = end.map_or("", |end| &self.rest[end + 1..]);
        let name = fold(name.map_or("".into(), |name| name.text).trim());
        Ok((!name.is_empty()).then(|| Expression::Property {
            name,
            value: value.unwrap_or(ValueTest::Exists),
        }))
    }

    fn any_value(&mut self) -> Result<Option<ValueTest>, FilterError> {
        let mut alternatives = Vec::new();
        let mut parts = Vec::new();
        loop {
            self.rest = self.rest.trim_start();
            if self.skip_or() {
                alternatives.extend(all_values(&mut parts));
            } else if self.is_at_end() {
                break;
            } else {
                parts.extend(self.value()?);
            }
        }
        alternatives.extend(all_values(&mut parts));
        Ok(match alternatives.len() {
            0 | 1 => alternatives.pop(),
            _ => Some(ValueTest::Any(alternatives)),
        })
    }

    fn value(&mut self) -> Result<Option<ValueTest>, FilterError> {
        let is_excluded = self.minuses();
        self.depth += 1;
        let value = self.positive_value();
        self.depth -= 1;
        Ok(match value? {
            Some(value) if is_excluded => Some(ValueTest::Not(Box::new(value))),
            value => value,
        })
    }

    fn positive_value(&mut self) -> Result<Option<ValueTest>, FilterError> {
        if let Some(rest) = self.rest.strip_prefix('(') {
            self.rest = rest;
            if self.depth > MOST_NESTED {
                return Ok(None);
            }
            let group = self.any_value()?;
            self.skip(')');
            return Ok(group);
        }
        if let Some(rest) = self.rest.strip_prefix(['<', '>']) {
            let order = match self.rest.starts_with('<') {
                true => Ordering::Less,
                false => Ordering::Greater,
            };
            self.rest = rest;
            return Ok(self.comparison(order));
        }
        self.refuse_regex()?;
        Ok(self.word(ends_word).map(|word| {
            let text = fold(word.text.trim());
            match word.is_quoted && !word.is_open {
                true => ValueTest::Is(text),
                false if matches!(&*word.text, "null" | "EMPTY") => ValueTest::Empty,
                false => ValueTest::Contains(text),
            }
        }))
    }

    fn comparison(&mut self, order: Ordering) -> Option<ValueTest> {
        let or_equal = self.skip('=');
        self.rest = self.rest.trim_start();
        if self.is_at_end() {
            return None;
        }
        Some(ValueTest::Compares {
            with: fold(self.word(ends_word)?.text.trim()),
            order,
            or_equal,
        })
    }
}

fn ends_word(character: char) -> bool {
    character.is_whitespace() || matches!(character, '(' | ')' | '[' | ']' | '"')
}

/// The text up to the quote that ends it, and where that is. `\"` is a quote in the text.
fn quoted(typed: &str) -> (Cow<'_, str>, Option<usize>) {
    let mut is_escaped = false;
    let end = typed.char_indices().find(|(_, character)| {
        let ends = *character == '"' && !is_escaped;
        is_escaped = *character == '\\' && !is_escaped;
        ends
    });
    let end = end.map(|(end, _)| end);
    let text = &typed[..end.unwrap_or(typed.len())];
    match text.contains("\\\"") {
        true => (text.replace("\\\"", "\"").into(), end),
        false => (text.into(), end),
    }
}

fn leaf(word: &Word<'_>, scope: Scope) -> Option<Expression> {
    let text = fold(word.text.trim());
    if text.is_empty() {
        return None;
    }
    let name = match scope {
        Scope::File => NameTest::File(text),
        Scope::Path => NameTest::Path(text.trim_start_matches('/').to_owned()),
        Scope::Tag => NameTest::Tag(
            text.trim_start_matches('#')
                .trim_end_matches('/')
                .to_owned(),
        ),
        Scope::Everything | Scope::Content => {
            let last_match = match word.is_quoted && !word.is_open {
                true => TermMatch::Exact,
                false => TermMatch::Prefix,
            };
            return Some(Expression::Text(TextTest {
                clause: Clause::new(&word.text, last_match, true, None)?,
                only_body: matches!(scope, Scope::Content),
                text,
            }));
        }
    };
    let is_unfinished =
        matches!(&name, NameTest::Path(text) | NameTest::Tag(text) if text.is_empty());
    (!is_unfinished).then_some(Expression::Name(name))
}

fn all(mut parts: Vec<Expression>) -> Expression {
    match parts.pop() {
        Some(only) if parts.is_empty() => only,
        last => {
            parts.extend(last);
            Expression::All(parts)
        }
    }
}

fn some_of(parts: &mut Vec<Expression>) -> Option<Expression> {
    (!parts.is_empty()).then(|| all(std::mem::take(parts)))
}

fn all_values(parts: &mut Vec<ValueTest>) -> Option<ValueTest> {
    match parts.len() {
        0 | 1 => parts.pop(),
        _ => Some(ValueTest::All(std::mem::take(parts))),
    }
}
