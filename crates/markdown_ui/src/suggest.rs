//! What a list of suggestions at the caret is made of. The list itself is in the note's editor.

use crate::verbatim::is_verbatim;
use editor::Snapshot;
use gpui::{Action, App, SharedString, Task, Window};
use markdown::Document;
use std::{fmt, ops::Range, rc::Rc};
use ui::Icon;

/// Suggests how the text that is being typed could go on.
///
/// A [`NoteEditor`](crate::NoteEditor) asks its sources one after the other each time a character
/// is typed, and shows what the first one answers.
pub trait SuggestionSource: 'static {
    /// `None` when the text before the caret is nothing that this source completes. That is the
    /// usual answer, so it should come at once, as [`Task::ready`].
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>>;
}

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

#[derive(Debug)]
pub struct Suggestions {
    /// The text that a suggestion takes the place of. It starts with what brought the list up.
    pub range: Range<usize>,
    pub items: Vec<Suggestion>,
    /// Whether Enter takes the first one right away. Without it, Enter starts a new line until the
    /// arrow keys choose one, for what often is the end of a line.
    pub selects_first: bool,
}

#[derive(Debug)]
pub struct Suggestion {
    pub label: SharedString,
    /// The bytes of the label that match what was typed.
    pub highlights: Vec<Range<usize>>,
    /// A few words at the end of the row, such as a folder.
    pub detail: Option<SharedString>,
    pub icon: Option<Icon>,
    pub accept: Accept,
}

impl Suggestion {
    pub fn new(label: impl Into<SharedString>, accept: Accept) -> Self {
        Self {
            label: label.into(),
            highlights: Vec::new(),
            detail: None,
            icon: None,
            accept,
        }
    }
}

type Run = dyn Fn(Range<usize>, &mut Window, &mut App);

/// What taking a suggestion does.
#[derive(Clone)]
pub enum Accept {
    /// Puts text in the place of what was typed, with the caret after it.
    Insert(String),
    /// Like `Insert`, with changes to other parts of the note that belong to it.
    InsertWith(String, Vec<(Range<usize>, String)>),
    /// Takes away what was typed and does an action where it was, as one undo step.
    Action(Rc<dyn Action>),
    /// Leaves everything to the source, which gets the range of what was typed.
    Run(Rc<Run>),
}

impl fmt::Debug for Accept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Insert(text) => f.debug_tuple("Insert").field(text).finish(),
            Self::InsertWith(text, more) => {
                f.debug_tuple("InsertWith").field(text).field(more).finish()
            }
            Self::Action(action) => f.debug_tuple("Action").field(&action.name()).finish(),
            Self::Run(_) => f.write_str("Run"),
        }
    }
}
