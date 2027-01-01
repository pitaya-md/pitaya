use std::{borrow::Cow, cmp::Ordering, ops::Range};

use super::{
    FileTest, FilterError, NameTest, ValueTest,
    text::{Matcher, Part, Pattern, Spelling, TextTest, Words},
    tree::Tree,
};
use crate::{
    fold::fold,
    query::{Clause, TermMatch, read_filter},
};

/// Deeper groups are read as if their parentheses were not there, so that no text that someone
/// pastes can fill the stack.
const MOST_NESTED: usize = 32;

type Parsed<T> = Result<Option<Tree<T>>, FilterError>;

/// What a word is compared with.
#[derive(Clone, Copy)]
enum Scope {
    Everything,
    Content,
    File,
    Path,
    Tag,
}

#[derive(Clone, Copy)]
enum Operator {
    Scope(Scope),
    Part(Part),
    Spelling(Spelling),
}

const OPERATORS: [(&str, Operator); 12] = [
    ("file:", Operator::Scope(Scope::File)),
    ("path:", Operator::Scope(Scope::Path)),
    ("content:", Operator::Scope(Scope::Content)),
    ("tag:", Operator::Scope(Scope::Tag)),
    ("match-case:", Operator::Spelling(Spelling::Exact)),
    ("ignore-case:", Operator::Spelling(Spelling::Any)),
    ("line:", Operator::Part(Part::Line)),
    ("block:", Operator::Part(Part::Block)),
    ("section:", Operator::Part(Part::Section)),
    ("task:", Operator::Part(Part::Task)),
    ("task-todo:", Operator::Part(Part::OpenTask)),
    ("task-done:", Operator::Part(Part::DoneTask)),
];

/// What the words of a part of the filter mean.
trait Meaning: Copy {
    type Test;
    /// The brackets that end a list of parts.
    const CLOSES: &[char];

    /// Reads a part that is neither a group nor excluded.
    fn read(self, parser: &mut Parser<'_>) -> Parsed<Self::Test>;
}

/// A whole file.
#[derive(Clone, Copy)]
struct InFile {
    scope: Scope,
    spelling: Spelling,
}

/// A part of the text of a note.
#[derive(Clone, Copy)]
struct InText(Spelling);

#[derive(Clone, Copy)]
struct InProperty(Spelling);

#[derive(Default)]
pub(super) struct Operators {
    pub tests: Vec<Tree<FileTest>>,
    /// In what was typed.
    pub ranges: Vec<Range<usize>>,
}

pub(super) struct Parser<'a> {
    rest: &'a str,
    depth: usize,
}

struct Word<'a> {
    text: Cow<'a, str>,
    is_quoted: bool,
    /// A quote that is still open may end in the middle of a word.
    is_open: bool,
}

impl Word<'_> {
    fn is_closed_quote(&self) -> bool {
        self.is_quoted && !self.is_open
    }

    fn test(&self, spelling: Spelling) -> Option<TextTest> {
        let last_match = match self.is_closed_quote() {
            true => TermMatch::Exact,
            false => TermMatch::Prefix,
        };
        Some(TextTest::Words(Words {
            clause: Clause::new(&self.text, last_match, true, None)?,
            spelled: (spelling == Spelling::Exact).then(|| self.text.trim().to_owned()),
        }))
    }
}

impl<'a> Parser<'a> {
    pub fn new(raw: &'a str) -> Self {
        Self {
            rest: raw,
            depth: 0,
        }
    }

    pub fn read_all(mut self) -> Result<Tree<FileTest>, FilterError> {
        let whole = InFile {
            scope: Scope::Everything,
            spelling: Spelling::Any,
        };
        let mut parts = Vec::new();
        while !self.rest.is_empty() {
            parts.extend(self.any(whole)?);
            // Only a parenthesis that closes nothing is left.
            self.skip(')');
        }
        Ok(Tree::all(parts).unwrap_or_else(Tree::everything))
    }

    /// What the operators about text ask for, and where they are. The rest is for a
    /// [`Query`](crate::Query), and so is an operator with nothing after it.
    pub fn read_operators(raw: &'a str) -> Result<Operators, FilterError> {
        let whole = InFile {
            scope: Scope::Everything,
            spelling: Spelling::Any,
        };
        let mut found = Operators::default();
        let mut at = 0;
        while let Some(start) = raw[at..].find(|character: char| !character.is_whitespace()) {
            at += start;
            let mut parser = Self::new(&raw[at..]);
            if parser.is_about_text() {
                let part = parser.part(whole)?;
                let end = raw.len() - parser.rest.len();
                if let Some(part) = part {
                    found.tests.push(part);
                    found.ranges.push(at..end);
                }
                at = end;
            } else if let Some(filter) = read_filter(raw, at) {
                at = filter.range.end;
            } else if let Some(typed) = raw[at..].strip_prefix('"') {
                at = typed.find('"').map_or(raw.len(), |end| at + 1 + end + 1);
            } else {
                let length = raw[at..].find(char::is_whitespace);
                at = length.map_or(raw.len(), |length| at + length);
            }
        }
        Ok(found)
    }

    fn is_about_text(&self) -> bool {
        let mut ahead = Self::new(self.rest);
        let operator = ahead.operator().and_then(|(_, operator)| operator);
        matches!(operator, Some(Operator::Part(_) | Operator::Spelling(_)))
            || regular_expression(self.rest).is_some()
    }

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

    /// Alternatives up to the end or to a closing bracket.
    fn any<M: Meaning>(&mut self, meaning: M) -> Parsed<M::Test> {
        let mut alternatives = Vec::new();
        let mut parts = Vec::new();
        loop {
            self.rest = self.rest.trim_start();
            if self.skip_or() {
                alternatives.extend(Tree::all(std::mem::take(&mut parts)));
            } else if self.rest.is_empty() || self.rest.starts_with(M::CLOSES) {
                break;
            } else {
                parts.extend(self.part(meaning)?);
            }
        }
        alternatives.extend(Tree::all(parts));
        Ok(Tree::any(alternatives))
    }

    fn part<M: Meaning>(&mut self, meaning: M) -> Parsed<M::Test> {
        let is_excluded = self.minuses();
        self.depth += 1;
        let part = self.positive_part(meaning);
        self.depth -= 1;
        Ok(match part? {
            Some(part) if is_excluded => Some(Tree::Not(Box::new(part))),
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

    fn positive_part<M: Meaning>(&mut self, meaning: M) -> Parsed<M::Test> {
        let Some(rest) = self.rest.strip_prefix('(') else {
            return meaning.read(self);
        };
        self.rest = rest;
        if self.is_deep() {
            return Ok(None);
        }
        let group = self.any(meaning)?;
        self.skip(')');
        Ok(group)
    }

    fn is_deep(&self) -> bool {
        self.depth > MOST_NESTED
    }

    /// An operator with something after it. Nothing is left of one that has nothing yet.
    fn operator(&mut self) -> Option<(&'static str, Option<Operator>)> {
        let (_, rest) = self.rest.split_once(':')?;
        let typed = &self.rest[..self.rest.len() - rest.len()];
        let mut operators = OPERATORS.iter();
        let (name, operator) = operators.find(|(name, _)| typed.eq_ignore_ascii_case(name))?;
        self.rest = rest;
        let is_unfinished =
            self.is_deep() || self.is_at_end() || rest.starts_with(char::is_whitespace);
        Some((name, (!is_unfinished).then_some(*operator)))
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

    fn pattern(&mut self, spelling: Spelling) -> Result<Option<Pattern>, FilterError> {
        let Some((pattern, length)) = regular_expression(self.rest) else {
            return Ok(None);
        };
        self.rest = &self.rest[length..];
        match Pattern::new(pattern, spelling) {
            Ok(pattern) => Ok(Some(pattern)),
            Err(error) => Err(FilterError::new(pattern, &error)),
        }
    }

    /// What follows a `[`, with the `]`.
    fn property(&mut self, spelling: Spelling) -> Parsed<FileTest> {
        self.rest = self.rest.trim_start();
        let ends = |character| matches!(character, ':' | ']');
        let name = match self.rest.starts_with(ends) {
            true => None,
            false => self.word(ends),
        };
        let value = match self.skip(':') {
            true => self.values(spelling)?,
            false => None,
        };
        let end = self.rest.find(']');
        self.rest = end.map_or("", |end| &self.rest[end + 1..]);
        let name = fold(name.map_or("".into(), |name| name.text).trim());
        Ok((!name.is_empty()).then(|| {
            Tree::Test(FileTest::Property {
                name,
                value: value.unwrap_or_else(Tree::everything),
            })
        }))
    }

    /// A parenthesis that closes nothing ends them, and what follows it in the brackets is lost.
    fn values(&mut self, spelling: Spelling) -> Parsed<ValueTest> {
        self.any(InProperty(spelling))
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

impl Meaning for InFile {
    type Test = FileTest;
    const CLOSES: &[char] = &[')'];

    fn read(self, parser: &mut Parser<'_>) -> Parsed<FileTest> {
        if let Some(rest) = parser.rest.strip_prefix('[') {
            parser.rest = rest;
            return parser.property(self.spelling);
        }
        if let Some((_, operator)) = parser.operator() {
            return match operator {
                None => Ok(None),
                Some(Operator::Scope(scope)) => parser.part(Self { scope, ..self }),
                Some(Operator::Spelling(spelling)) => parser.part(Self { spelling, ..self }),
                Some(Operator::Part(part)) => {
                    let has = parser.part(InText(self.spelling))?;
                    Ok(has.map(|has| {
                        let has = Box::new(has);
                        Tree::Test(FileTest::Text {
                            test: TextTest::In { part, has },
                            only_body: true,
                            name: None,
                        })
                    }))
                }
            };
        }
        let name = |matcher| match self.scope {
            Scope::File => Some(NameTest::File(matcher)),
            Scope::Path => Some(NameTest::Path(matcher)),
            Scope::Tag => Some(NameTest::Tag(matcher)),
            Scope::Everything | Scope::Content => None,
        };
        let only_body = matches!(self.scope, Scope::Content);
        if let Some(pattern) = parser.pattern(self.spelling)? {
            let matcher = Matcher::Pattern(pattern.clone());
            return Ok(Some(Tree::Test(match name(matcher.clone()) {
                Some(test) => FileTest::Name(test),
                None => FileTest::Text {
                    test: TextTest::Pattern(pattern),
                    only_body,
                    name: (!only_body).then_some(matcher),
                },
            })));
        }
        let Some(word) = parser.word(ends_word) else {
            return Ok(None);
        };
        let text = word.text.trim();
        let wanted = match self.scope {
            Scope::Path => text.trim_start_matches('/'),
            Scope::Tag => text.trim_start_matches('#').trim_end_matches('/'),
            _ => text,
        };
        if wanted.is_empty() {
            return Ok(None);
        }
        let matcher = Matcher::new(wanted, self.spelling);
        if let Some(test) = name(matcher.clone()) {
            return Ok(Some(Tree::Test(FileTest::Name(test))));
        }
        let test = word.test(self.spelling);
        Ok(test.map(|test| {
            Tree::Test(FileTest::Text {
                test,
                only_body,
                name: (!only_body).then_some(matcher),
            })
        }))
    }
}

impl Meaning for InText {
    type Test = TextTest;
    const CLOSES: &[char] = &[')'];

    fn read(self, parser: &mut Parser<'_>) -> Parsed<TextTest> {
        let Self(spelling) = self;
        if parser.rest.starts_with('[') {
            return Err(FilterError::AboutFiles("[property]"));
        }
        if let Some((name, operator)) = parser.operator() {
            return match operator {
                None => Ok(None),
                Some(Operator::Scope(Scope::Everything | Scope::Content)) => parser.part(self),
                Some(Operator::Scope(Scope::File | Scope::Path | Scope::Tag)) => {
                    Err(FilterError::AboutFiles(name))
                }
                Some(Operator::Spelling(spelling)) => parser.part(Self(spelling)),
                Some(Operator::Part(part)) => {
                    let has = parser.part(self)?.map(Box::new);
                    Ok(has.map(|has| Tree::Test(TextTest::In { part, has })))
                }
            };
        }
        if let Some(pattern) = parser.pattern(spelling)? {
            return Ok(Some(Tree::Test(TextTest::Pattern(pattern))));
        }
        let Some(word) = parser.word(ends_word) else {
            return Ok(None);
        };
        // `task:""` asks for any task.
        if word.is_closed_quote() && word.text.is_empty() {
            return Ok(Some(Tree::everything()));
        }
        Ok(word.test(spelling).map(Tree::Test))
    }
}

impl Meaning for InProperty {
    type Test = ValueTest;
    const CLOSES: &[char] = &[')', ']'];

    fn read(self, parser: &mut Parser<'_>) -> Parsed<ValueTest> {
        let Self(spelling) = self;
        if let Some(rest) = parser.rest.strip_prefix(['<', '>']) {
            let order = match parser.rest.starts_with('<') {
                true => Ordering::Less,
                false => Ordering::Greater,
            };
            parser.rest = rest;
            return Ok(parser.comparison(order).map(Tree::Test));
        }
        if let Some(pattern) = parser.pattern(spelling)? {
            let test = ValueTest::Contains(Matcher::Pattern(pattern));
            return Ok(Some(Tree::Test(test)));
        }
        Ok(parser.word(ends_word).map(|word| {
            let matcher = Matcher::new(word.text.trim(), spelling);
            Tree::Test(match word.is_closed_quote() {
                true => ValueTest::Is(matcher),
                false if matches!(&*word.text, "null" | "EMPTY") => ValueTest::Empty,
                false => ValueTest::Contains(matcher),
            })
        }))
    }
}

/// The expression between two slashes that `text` starts with, and how long it is with them. A
/// slash in the expression needs a `\` before it. So `/home/me/` is a path.
fn regular_expression(text: &str) -> Option<(&str, usize)> {
    let pattern = text.strip_prefix('/')?;
    let end = unescaped(pattern, '/')?;
    let after = &pattern[end + 1..];
    let is_whole = end > 0 && after.chars().next().is_none_or(ends_word);
    is_whole.then_some((&pattern[..end], end + 2))
}

fn ends_word(character: char) -> bool {
    character.is_whitespace() || matches!(character, '(' | ')' | '[' | ']' | '"')
}

/// The text up to the quote that ends it, and where that is. `\"` is a quote in the text.
fn quoted(typed: &str) -> (Cow<'_, str>, Option<usize>) {
    let end = unescaped(typed, '"');
    let text = &typed[..end.unwrap_or(typed.len())];
    match text.contains("\\\"") {
        true => (text.replace("\\\"", "\"").into(), end),
        false => (text.into(), end),
    }
}

/// Where the first of these characters is that has no `\` before it.
fn unescaped(text: &str, wanted: char) -> Option<usize> {
    let mut is_escaped = false;
    let found = text.char_indices().find(|(_, character)| {
        let is_found = *character == wanted && !is_escaped;
        is_escaped = *character == '\\' && !is_escaped;
        is_found
    });
    found.map(|(at, _)| at)
}
