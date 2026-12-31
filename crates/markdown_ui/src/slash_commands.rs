//! The commands that `/` lists.

use crate::{
    actions::*,
    suggest::{Accept, Suggestion, SuggestionSource, Suggestions, Typed},
};
use gpui::{Action, App, SharedString, Task};
use std::{ops::Range, rc::Rc};
use ui::IconName;

const LIMIT: usize = 9;
const LONGEST_QUERY: usize = 64;

/// A command in the list of `/`.
#[derive(Clone)]
pub struct SlashCommand {
    pub label: SharedString,
    /// Other words that find it, in lower case.
    pub aliases: &'static [&'static str],
    pub icon: IconName,
    pub action: Rc<dyn Action>,
}

impl SlashCommand {
    pub fn new(
        label: impl Into<SharedString>,
        aliases: &'static [&'static str],
        icon: IconName,
        action: impl Action,
    ) -> Self {
        Self {
            label: label.into(),
            aliases,
            icon,
            action: Rc::new(action),
        }
    }

    /// The commands for Markdown, in the order of the list.
    pub fn markdown() -> Vec<Self> {
        use IconName as Icon;
        const FORMULA: &[&str] = &["math", "equation", "latex"];
        let new = Self::new;
        vec![
            new("Heading 1", &["h1", "title"], Icon::Heading, ToggleHeading1),
            Self::new("Heading 2", &["h2", "title"], Icon::Heading, ToggleHeading2),
            Self::new("Heading 3", &["h3", "title"], Icon::Heading, ToggleHeading3),
            Self::new("Bold", &["strong"], Icon::Bold, ToggleStrong),
            Self::new("Italic", &["emphasis"], Icon::Italic, ToggleEmphasis),
            Self::new("Inline Formula", FORMULA, Icon::Function, ToggleMath),
            Self::new("Link", &["url"], Icon::Link, ToggleLink),
            Self::new(
                "Bulleted List",
                &["unordered", "ul"],
                Icon::ListUnordered,
                ToggleBulletedList,
            ),
            Self::new(
                "Numbered List",
                &["ordered", "ol"],
                Icon::ListOrdered,
                ToggleNumberedList,
            ),
            Self::new(
                "Task List",
                &["checkbox", "todo"],
                Icon::ListChecklist,
                ToggleTask,
            ),
            Self::new("Quote", &["blockquote"], Icon::Blockquote, ToggleQuote),
            Self::new(
                "Strikethrough",
                &[],
                Icon::Strikethrough,
                ToggleStrikethrough,
            ),
            Self::new("Inline Code", &[], Icon::Code, ToggleCode),
            Self::new("Code Block", &["fence"], Icon::CodeBlock, InsertCodeBlock),
            Self::new("Formula Block", FORMULA, Icon::Variable, InsertMathBlock),
            Self::new(
                "Callout",
                &["note", "admonition"],
                Icon::ChatQuote,
                InsertCallout,
            ),
            Self::new("Image", &["picture"], Icon::Image, InsertImage),
            Self::new("Table", &[], Icon::Table, InsertTable),
        ]
    }

    /// How well a query in lower case finds the command, the best first, with the part of the label
    /// that it is.
    fn rank(&self, query: &str) -> Option<(u8, Option<Range<usize>>)> {
        if query.is_empty() {
            return Some((0, None));
        }
        // Only ASCII letters change here, so that positions stay right.
        let label = self.label.to_ascii_lowercase();
        let found = |start: usize| Some(start..start + query.len());
        let word = label
            .match_indices(query)
            .map(|(start, _)| start)
            .find(|start| *start == 0 || label[..*start].ends_with(' '));
        if let Some(start) = word {
            return Some((u8::from(start > 0), found(start)));
        }
        if label.replace(' ', "").starts_with(query) {
            return Some((1, None));
        }
        if self.aliases.iter().any(|alias| alias.starts_with(query)) {
            return Some((2, None));
        }
        label.find(query).map(|start| (3, found(start)))
    }
}

type Commands = dyn Fn(&App) -> Vec<SlashCommand>;

/// Lists commands after `/` at the start of a word.
pub struct SlashCommands {
    commands: Box<Commands>,
}

impl SlashCommands {
    /// `commands` is asked each time the list shows, so that it can have templates in it.
    pub fn new(commands: impl Fn(&App) -> Vec<SlashCommand> + 'static) -> Self {
        Self {
            commands: Box::new(commands),
        }
    }
}

impl Default for SlashCommands {
    fn default() -> Self {
        Self::new(|_| SlashCommand::markdown())
    }
}

impl SuggestionSource for SlashCommands {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        let is_part = |part: char| !part.is_whitespace() && !matches!(part, '/' | '[' | ']');
        let range = typed
            .word('/', is_part)
            .filter(|range| range.len() <= LONGEST_QUERY);
        let Some(range) = range else {
            return Task::ready(None);
        };
        let query = typed.text().slice(range.start + 1..range.end);
        let query = query.to_ascii_lowercase();
        let mut found = (self.commands)(cx)
            .into_iter()
            .filter_map(|command| Some((command.rank(&query)?, command)))
            .collect::<Vec<_>>();
        found.sort_by_key(|((rank, _), _)| *rank);
        let items = found.into_iter().take(LIMIT);
        let items = items.map(|((_, highlight), command)| Suggestion {
            highlights: highlight.into_iter().collect(),
            icon: Some(command.icon.into()),
            ..Suggestion::new(command.label, Accept::Action(command.action))
        });
        Task::ready(Some(Suggestions {
            range,
            items: items.collect(),
            selects_first: true,
        }))
    }
}
