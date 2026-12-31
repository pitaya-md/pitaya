//! The commands on plain text. `‸` is the end of a selection that moves and `‹` the other end.

mod lines;
mod links;
mod lists;
mod properties;
mod styles;
mod tables;
mod turn;

use editor::{Buffer, LineEnding, Selection, Selections, Snapshot};
use gpui::{AppContext, TestAppContext};
use markdown_ui::commands::{Answer, Note};

pub fn snapshot(text: &str) -> Snapshot {
    let mut cx = TestAppContext::single();
    let buffer = cx.new(|_| Buffer::new(text));
    cx.read(|cx| buffer.read(cx).snapshot())
}

/// The first selection is the primary one.
pub fn unmark(marked: &str) -> (String, Selections) {
    let mut text = String::new();
    let mut selections = Vec::new();
    let mut anchor = None;
    let mut head = None;
    for character in marked.chars() {
        match character {
            '‹' => match head.take() {
                Some(head) if text.len() > head => {
                    selections.push(Selection::new(text.len(), head))
                }
                _ => anchor = Some(text.len()),
            },
            '‸' => match anchor.take() {
                Some(anchor) => selections.push(Selection::new(anchor, text.len())),
                None => selections.extend(head.replace(text.len()).map(Selection::caret)),
            },
            _ => text.push(character),
        }
    }
    selections.extend(head.map(Selection::caret));
    let mut selections = selections.into_iter();
    let primary = selections.next().expect("a selection");
    (text, Selections::new(primary, selections))
}

pub fn mark(text: &str, selections: &Selections) -> String {
    let mut marked = text.to_owned();
    let selections: Vec<_> = selections.iter().collect();
    for selection in selections.iter().rev() {
        if !selection.is_caret() {
            let range = selection.range();
            let (first, last) = if selection.is_reversed() {
                ('‸', '‹')
            } else {
                ('‹', '‸')
            };
            marked.insert(range.end, last);
            marked.insert(range.start, first);
        } else {
            marked.insert(selection.head, '‸');
        }
    }
    marked
}

/// `None` when the command leaves the key to its usual meaning.
pub fn try_run(command: impl FnOnce(Note, &Selections) -> Answer, marked: &str) -> Option<String> {
    let (text, selections) = unmark(marked);
    let text = snapshot(&text);
    let line_ending = if marked.contains("\r\n") {
        LineEnding::CrLf
    } else {
        LineEnding::Lf
    };
    let note = Note::parse(&text, line_ending).expect("the text can be parsed");
    let edited = command(note, &selections).expect("the command makes a valid change")?;
    let after = text.apply(&edited.changes).to_string();
    Some(mark(&after, &edited.selections))
}

pub fn run(command: impl FnOnce(Note, &Selections) -> Answer, marked: &str) -> String {
    try_run(command, marked).unwrap_or_else(|| "the usual meaning".to_owned())
}
