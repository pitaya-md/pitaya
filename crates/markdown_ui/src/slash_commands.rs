//! The commands that `/` lists.

use crate::{
    actions::*,
    suggest::{Accept, Suggestion, SuggestionSource, Suggestions},
};
use gpui::{Action, App, Task};
use note_text::{TextCommand, Typed};
use std::rc::Rc;

const LIMIT: usize = 9;

/// Lists commands after `/` at the start of a word.
pub struct SlashCommands;

impl SuggestionSource for SlashCommands {
    fn suggest(&self, typed: &Typed, _: &mut App) -> Task<Option<Suggestions>> {
        let Some(range) = typed.command() else {
            return Task::ready(None);
        };
        let found = TextCommand::search(&typed.text().slice(range.start + 1..range.end));
        let items = found.into_iter().take(LIMIT);
        let items = items.map(|(command, highlight)| Suggestion {
            highlights: highlight.into_iter().collect(),
            icon: Some(command.icon().into()),
            ..Suggestion::new(command.label(), Accept::Action(action(command)))
        });
        Task::ready(Some(Suggestions {
            range,
            items: items.collect(),
            selects_first: true,
        }))
    }
}

fn action(command: TextCommand) -> Rc<dyn Action> {
    match command {
        TextCommand::Heading1 => Rc::new(ToggleHeading1),
        TextCommand::Heading2 => Rc::new(ToggleHeading2),
        TextCommand::Heading3 => Rc::new(ToggleHeading3),
        TextCommand::Bold => Rc::new(ToggleStrong),
        TextCommand::Italic => Rc::new(ToggleEmphasis),
        TextCommand::InlineFormula => Rc::new(ToggleMath),
        TextCommand::Link => Rc::new(ToggleLink),
        TextCommand::BulletedList => Rc::new(ToggleBulletedList),
        TextCommand::NumberedList => Rc::new(ToggleNumberedList),
        TextCommand::TaskList => Rc::new(ToggleTask),
        TextCommand::Quote => Rc::new(ToggleQuote),
        TextCommand::Strikethrough => Rc::new(ToggleStrikethrough),
        TextCommand::InlineCode => Rc::new(ToggleCode),
        TextCommand::CodeBlock => Rc::new(InsertCodeBlock),
        TextCommand::FormulaBlock => Rc::new(InsertMathBlock),
        TextCommand::Callout => Rc::new(InsertCallout),
        TextCommand::Image => Rc::new(InsertImage),
        TextCommand::Table => Rc::new(InsertTable),
    }
}
