//! What a list of suggestions at the caret is made of. The list itself is in the note's editor.

use gpui::{Action, App, SharedString, Task, Window};
use note_text::Typed;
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
