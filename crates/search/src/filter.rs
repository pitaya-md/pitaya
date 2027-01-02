mod parser;
mod text;
mod tree;

use language::tr;
use std::{borrow::Cow, cmp::Ordering, ops::Range, sync::Arc, time::SystemTime};

use rustc_hash::FxHashMap;

use crate::{
    cancel::{CancelToken, Cancelled},
    document::Note,
    fold::fold,
    parallel::in_parallel,
    segment::Field,
    snapshot::{PostingSink, Snapshot},
};
use parser::{Operators, Parser};
use text::{Matcher, Notes, ReadText, TextTest};
use tree::Tree;

/// Says which files to keep: words that all have to be there, `"exact phrases"`, `OR`, `-` for what
/// must not be there, groups in parentheses, `file:`, `path:`, `content:` and `tag:`, and
/// `[property]` or `[property:value]`.
///
/// `line:`, `block:`, `section:`, `task:`, `task-todo:` and `task-done:` want all of their words in
/// one such part of the text. `/a regular expression/` goes where a word does, and `match-case:`
/// and `ignore-case:` say whether capital letters and accents count.
///
/// A [`Query`](crate::Query) ranks notes that come close. A filter has no ranks and forgives no
/// typos, because it also has to tell what to leave out.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter(Tree<FileTest>);

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FilterError {
    #[error("{}", tr!("“{filter}” is about files, so it cannot be inside “line:”, “task:” and \
                       the like", filter = .0))]
    AboutFiles(&'static str),
    #[error("{}", tr!("“[property]” does not work in this search"))]
    Property,
    #[error("{}", tr!("“/{pattern}/” does not work: {problem}"))]
    Pattern { pattern: String, problem: String },
}

impl FilterError {
    fn new(pattern: &str, error: &regex::Error) -> Self {
        // The lines before the last one point at the place with spaces.
        let error = error.to_string();
        let problem = error.lines().next_back().unwrap_or_default();
        Self::Pattern {
            pattern: pattern.to_owned(),
            problem: problem.trim_start_matches("error: ").to_owned(),
        }
    }
}

/// A file as a filter sees it, apart from the text.
pub trait Subject {
    /// Relative to the vault, with `/` separators. The index knows a note by it.
    fn path(&self) -> &str;

    /// Without `#`.
    fn tags(&self) -> impl Iterator<Item = &str>;

    /// The values of a property, with any case of its name. `None` when the file does not have it,
    /// and nothing in the list when it has no value.
    fn property(&self, name: &str) -> Option<Vec<Cow<'_, str>>>;
}

/// A note of the index, which does not know its properties.
impl Subject for Note {
    fn path(&self) -> &str {
        &self.path
    }

    fn tags(&self) -> impl Iterator<Item = &str> {
        self.tags()
    }

    fn property(&self, _: &str) -> Option<Vec<Cow<'_, str>>> {
        None
    }
}

/// A filter with the notes that have its words, as of one snapshot of the index.
#[derive(Clone, Debug)]
pub struct PreparedFilter(Arc<Answers>);

#[derive(Debug)]
struct Answers {
    filter: Filter,
    tests: Tree<Prepared>,
    /// What the notes say that had to be read, by path.
    read: FxHashMap<Arc<str>, Answer>,
}

/// What a note says to each test that the index cannot answer.
#[derive(Clone, Debug)]
struct Answer {
    /// Of the note when it was read.
    modified: SystemTime,
    passes: Box<[bool]>,
}

#[derive(Clone, Debug, PartialEq)]
enum FileTest {
    Text {
        test: TextTest,
        /// Leaves out the title, the tags and the properties.
        only_body: bool,
        /// What is enough in the name of a file, which the index may not have.
        name: Option<Matcher>,
    },
    Name(NameTest),
    Property {
        name: String,
        value: Tree<ValueTest>,
    },
}

#[derive(Clone, Debug, PartialEq)]
enum NameTest {
    File(Matcher),
    Path(Matcher),
    Tag(Matcher),
}

#[derive(Clone, Debug, PartialEq)]
enum ValueTest {
    Empty,
    Contains(Matcher),
    Is(Matcher),
    Compares {
        /// Folded.
        with: String,
        order: Ordering,
        or_equal: bool,
    },
}

#[derive(Debug)]
enum Prepared {
    Found {
        notes: Notes,
        name: Option<Matcher>,
    },
    /// Only the text of a note tells.
    Read {
        /// The place of the test in the answers.
        place: usize,
        /// `None` when it can be any note.
        candidates: Option<Notes>,
        name: Option<Matcher>,
    },
    Name(NameTest),
    Property {
        name: String,
        value: Tree<ValueTest>,
    },
}

/// Keeps everything.
impl Default for Filter {
    fn default() -> Self {
        Self(Tree::everything())
    }
}

impl Filter {
    /// Reads what somebody is still typing: what is not finished asks for nothing yet.
    pub fn parse(raw: &str) -> Result<Self, FilterError> {
        Parser::new(raw).read_all().map(Self)
    }

    /// Takes only the operators that are about text out of a search, and says where they are.
    pub(crate) fn parse_operators(
        raw: &str,
    ) -> Result<(Option<Self>, Vec<Range<usize>>), FilterError> {
        let Operators { tests, ranges } = Parser::read_operators(raw)?;
        let filter = Tree::all(tests).map(Self);
        if let Some(Self(tests)) = &filter {
            tests.try_map(&mut |test| match test {
                FileTest::Property { .. } => Err(FilterError::Property),
                FileTest::Text { .. } | FileTest::Name(_) => Ok(()),
            })?;
        }
        Ok((filter, ranges))
    }

    /// Where the body of a note has what is asked of its text.
    pub(crate) fn places(&self, text: &str) -> Vec<Range<usize>> {
        let mut tests = Vec::new();
        self.0.visit_wanted(&mut |test| {
            if let FileTest::Text { test, .. } = test {
                tests.push(test);
            }
        });
        ReadText::new(text, &CancelToken::new()).places(tests)
    }

    /// Whether it keeps every file.
    pub fn is_empty(&self) -> bool {
        matches!(&self.0, Tree::All(parts) if parts.is_empty())
    }

    /// Finds the notes. Runs on the calling thread and a few others, so call it from a background
    /// one.
    ///
    /// `read` gives the whole text of a note. It is only called for notes that the index cannot
    /// decide about, and not for those that did not change since one of the `earlier` filters, if
    /// that is the same one.
    pub fn prepare(
        &self,
        index: &Snapshot,
        earlier: &[PreparedFilter],
        read: impl Fn(&str) -> Option<Arc<str>> + Sync,
        cancel: &CancelToken,
    ) -> Result<PreparedFilter, Cancelled> {
        let mut unread = Vec::new();
        let tests = self.0.try_map(&mut |test| {
            Ok(match test {
                FileTest::Name(test) => Prepared::Name(test.clone()),
                FileTest::Property { name, value } => Prepared::Property {
                    name: name.clone(),
                    value: value.clone(),
                },
                FileTest::Text {
                    test: TextTest::Words(words),
                    only_body,
                    name,
                } if words.spelled.is_none() => Prepared::Found {
                    notes: words.notes(*only_body, index, cancel)?,
                    name: name.clone(),
                },
                FileTest::Text {
                    test,
                    only_body,
                    name,
                } => {
                    unread.push((test, *only_body));
                    Prepared::Read {
                        place: unread.len() - 1,
                        candidates: test.candidates(*only_body, index, cancel)?,
                        name: name.clone(),
                    }
                }
            })
        })?;
        let mut answers = FxHashMap::default();
        if !unread.is_empty() {
            let mut earlier = earlier.iter().map(|PreparedFilter(answers)| answers);
            let earlier = earlier.find(|answers| answers.filter == *self);
            let mut stale = Vec::new();
            for note in index.notes().filter(|note| is_undecided(&tests, note)) {
                let known = earlier.and_then(|answers| answers.read.get(&note.id));
                match known.filter(|answer| answer.modified == note.modified) {
                    Some(answer) => {
                        answers.insert(Arc::clone(&note.id), answer.clone());
                    }
                    None => stale.push(note),
                }
            }
            let passes = in_parallel(stale.len(), cancel, |index| {
                let text = read(&stale[index].path)?;
                let text = ReadText::new(&text, cancel);
                let passes = unread.iter();
                let passes = passes.map(|(test, only_body)| text.has(test, *only_body));
                Some(passes.collect())
            })?;
            let new = stale.iter().zip(passes).filter_map(|(note, passes)| {
                let modified = note.modified;
                Some((
                    Arc::clone(&note.id),
                    Answer {
                        modified,
                        passes: passes?,
                    },
                ))
            });
            answers.extend(new);
        }
        Ok(PreparedFilter(Arc::new(Answers {
            filter: self.clone(),
            tests,
            read: answers,
        })))
    }
}

/// Whether the answer depends on the text of the note, or on what the index does not know.
fn is_undecided(tests: &Tree<Prepared>, note: &Note) -> bool {
    let has_name = |name: &Option<Matcher>| {
        let name = name.as_ref();
        name.is_some_and(|name| name.is_in(file_name(&note.path)))
    };
    let answer = tests.decide(&|test| match test {
        Prepared::Found { notes, name } => Some(notes.contains(&note.id) || has_name(name)),
        Prepared::Read {
            candidates, name, ..
        } => {
            let is_candidate = candidates
                .as_ref()
                .is_none_or(|notes| notes.contains(&note.id));
            match has_name(name) {
                true => Some(true),
                false => (!is_candidate).then_some(false),
            }
        }
        Prepared::Name(NameTest::File(name)) => Some(name.is_in(file_name(&note.path))),
        Prepared::Name(NameTest::Path(name)) => Some(name.is_in(&note.path)),
        Prepared::Name(NameTest::Tag(_)) | Prepared::Property { .. } => None,
    });
    answer.is_none()
}

impl PreparedFilter {
    pub fn accepts(&self, file: &impl Subject) -> bool {
        let Self(answers) = self;
        let has_name = |name: &Option<Matcher>| {
            let name = name.as_ref();
            name.is_some_and(|name| name.is_in(file_name(file.path())))
        };
        answers.tests.accepts(&|test| match test {
            Prepared::Found { notes, name } => notes.contains(file.path()) || has_name(name),
            Prepared::Read { place, name, .. } => {
                let answer = answers.read.get(file.path());
                answer.is_some_and(|answer| answer.passes[*place]) || has_name(name)
            }
            Prepared::Name(NameTest::File(name)) => name.is_in(file_name(file.path())),
            Prepared::Name(NameTest::Path(name)) => name.is_in(file.path()),
            Prepared::Name(NameTest::Tag(wanted)) => file.tags().any(|tag| wanted.has_tag(tag)),
            Prepared::Property { name, value } => file
                .property(name)
                .is_some_and(|values| value.accepts(&|test| test.accepts(&values))),
        })
    }

    /// Whether a tag is one that the filter asks for, or the filter asks for none.
    pub fn shows_tag(&self, tag: &str) -> bool {
        let (mut asks, mut is_wanted) = (false, false);
        self.0.tests.visit_wanted(&mut |test| {
            if let Prepared::Name(NameTest::Tag(wanted)) = test {
                asks = true;
                is_wanted = is_wanted || wanted.has_tag(tag);
            }
        });
        is_wanted || !asks
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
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
    fn accepts(&self, values: &[Cow<'_, str>]) -> bool {
        match self {
            Self::Empty => values.iter().all(|value| value.is_empty()),
            Self::Contains(text) => values.iter().any(|value| text.is_in(value)),
            Self::Is(text) => values.iter().any(|value| text.is(value)),
            Self::Compares {
                with,
                order,
                or_equal,
            } => values.iter().any(|value| {
                compare(&fold(value), with)
                    .is_some_and(|found| found == *order || *or_equal && found == Ordering::Equal)
            }),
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
