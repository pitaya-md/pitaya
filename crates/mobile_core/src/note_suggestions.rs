use std::{cmp::Reverse, ops::Range};

use note_text::{TextCommand, Typed};
use notes_index::{Snapshot, WantedLink};
use search::{CancelToken, Cancelled};
use vault::VaultPath;

use crate::{CoreError, OpenVault, PassagePart, open_vault::parse};

/// How many a phone shows without a long list.
const MOST: usize = 20;
/// How many of the notes that changed last come before the others.
const RECENT: usize = 10;

/// The text before the cursor that a list of suggestions can finish.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum TypedStart {
    /// After `/`.
    Command { query: String },
    /// After `[[`.
    Link { target: String },
    /// After `#`.
    Tag { query: String },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteSuggestion {
    /// The label, with what matches the typed text.
    pub parts: Vec<PassagePart>,
    /// The folder of a note, the level of a heading, or how many notes have a tag.
    pub detail: Option<String>,
    /// The name of the icon of a command.
    pub icon: Option<String>,
    pub choice: SuggestionChoice,
}

/// What takes the place of the typed text, for [`OpenNote::choose`](crate::OpenNote::choose).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SuggestionChoice {
    Text { text: String },
    Command { command: String },
}

impl TypedStart {
    /// What is before the cursor, and what a suggestion takes the place of.
    pub(crate) fn of(typed: &Typed) -> Option<(Range<usize>, Self)> {
        let query = |range: &Range<usize>| typed.text().slice(range.start + 1..range.end).into();
        if let Some(link) = typed.wiki_link() {
            let target = link.target;
            return Some((link.range, Self::Link { target }));
        }
        if let Some(range) = typed.tag() {
            let query = query(&range);
            return Some((range, Self::Tag { query }));
        }
        let range = typed.command()?;
        let query = query(&range);
        Some((range, Self::Command { query }))
    }
}

#[uniffi::export]
impl OpenVault {
    /// What can finish the text that a person types in `note`, the best first.
    pub fn suggest(&self, note: &str, typed: TypedStart) -> Result<Vec<NoteSuggestion>, CoreError> {
        let found = match typed {
            TypedStart::Command { query } => return Ok(commands(&query)),
            TypedStart::Tag { query } => tags(&self.notes()?, &query),
            TypedStart::Link { target } => {
                links(&self.notes()?, &parse(note)?, &target, &self.changed_last())
            }
        };
        // Nobody cancels it.
        Ok(found.unwrap_or_default())
    }
}

impl OpenVault {
    fn changed_last(&self) -> Vec<VaultPath> {
        let files = self.vault().snapshot();
        let notes = files.entries().filter(|entry| entry.path().is_markdown());
        let notes = notes.filter_map(|entry| Some((entry.stamp()?.modified, entry.path())));
        let mut notes: Vec<_> = notes.collect();
        notes.sort_by_key(|(modified, _)| Reverse(*modified));
        let notes = notes.into_iter().take(RECENT);
        notes.map(|(_, path)| path.clone()).collect()
    }
}

fn commands(query: &str) -> Vec<NoteSuggestion> {
    let found = TextCommand::search(query).into_iter();
    let found = found.map(|(command, highlight)| NoteSuggestion {
        parts: parts(command.label().as_str(), highlight.as_slice()),
        detail: None,
        icon: Some(command.icon().name().to_owned()),
        choice: SuggestionChoice::Command {
            command: id(command).to_owned(),
        },
    });
    found.collect()
}

fn tags(notes: &Snapshot, query: &str) -> Result<Vec<NoteSuggestion>, Cancelled> {
    let found = notes.suggest_tags(query, MOST, &CancelToken::new())?;
    if matches!(found.as_slice(), [only] if only.tag == query) {
        return Ok(Vec::new());
    }
    let found = found.into_iter().map(|found| NoteSuggestion {
        parts: parts(found.tag, &found.ranges),
        detail: Some(found.count.to_string()),
        icon: None,
        choice: SuggestionChoice::Text {
            text: format!("#{} ", found.tag),
        },
    });
    Ok(found.collect())
}

fn links(
    notes: &Snapshot,
    note: &VaultPath,
    target: &str,
    recent: &[VaultPath],
) -> Result<Vec<NoteSuggestion>, Cancelled> {
    let cancel = CancelToken::new();
    match WantedLink::of(target) {
        Some(WantedLink::File(query)) => {
            let found = notes.suggest_links(query, recent, MOST, &cancel)?;
            let found = found.into_iter().map(|found| NoteSuggestion {
                parts: parts(&found.label, &found.ranges),
                detail: found.detail,
                icon: None,
                choice: SuggestionChoice::Text { text: found.link },
            });
            Ok(found.collect())
        }
        Some(WantedLink::Heading { note: name, query }) => {
            let Some(path) = notes.follow_wiki_link(name, note) else {
                return Ok(Vec::new());
            };
            let found = notes.suggest_heading_links(name, path, query, MOST, &cancel)?;
            let found = found.into_iter().map(|found| NoteSuggestion {
                parts: parts(&found.label, &found.ranges),
                detail: Some(format!("H{}", found.level)),
                icon: None,
                choice: SuggestionChoice::Text { text: found.link },
            });
            Ok(found.collect())
        }
        Some(WantedLink::Block { .. }) | None => Ok(Vec::new()),
    }
}

fn parts(label: &str, matches: &[Range<usize>]) -> Vec<PassagePart> {
    let mut parts = Vec::new();
    let mut add = |range: Range<usize>, is_match| {
        if !range.is_empty() {
            parts.push(PassagePart {
                text: label[range].to_owned(),
                is_match,
            });
        }
    };
    let mut end = 0;
    for found in matches {
        add(end..found.start, false);
        add(found.clone(), true);
        end = found.end;
    }
    add(end..label.len(), false);
    parts
}

/// The name that the app and [`OpenNote::run`](crate::OpenNote::run) know a command by.
fn id(command: TextCommand) -> &'static str {
    match command {
        TextCommand::Heading1 => "format.heading-1",
        TextCommand::Heading2 => "format.heading-2",
        TextCommand::Heading3 => "format.heading-3",
        TextCommand::Bold => "format.bold",
        TextCommand::Italic => "format.italic",
        TextCommand::InlineFormula => "format.inline-math",
        TextCommand::Link => "format.link",
        TextCommand::BulletedList => "format.unordered-list",
        TextCommand::NumberedList => "format.ordered-list",
        TextCommand::TaskList => "format.task-list",
        TextCommand::Quote => "format.blockquote",
        TextCommand::Strikethrough => "format.strikethrough",
        TextCommand::InlineCode => "format.inline-code",
        TextCommand::CodeBlock => "format.code-block",
        TextCommand::FormulaBlock => "format.math-block",
        TextCommand::Callout => "format.callout",
        TextCommand::Image => "format.image",
        TextCommand::Table => "format.table",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_and_a_tag_finish_with_what_the_vault_has() {
        let folder = tempfile::tempdir().unwrap();
        let vault = OpenVault::new(folder.path().to_str().unwrap()).unwrap();
        let note = "---\naliases: [Ship]\n---\n## First day\n#travel/boat";
        vault.write_text("Work/Plan.md", note, false).unwrap();
        vault.write_text("Trip.md", "", false).unwrap();
        let suggest = |typed| {
            let found = vault.suggest("Trip.md", typed).unwrap();
            let found = found.into_iter().map(|found| {
                let label: String = found.parts.into_iter().map(|part| part.text).collect();
                (label, found.detail.unwrap_or_default(), found.choice)
            });
            found.collect::<Vec<_>>()
        };
        let entry = |label: &str, detail: &str, text: &str| {
            let choice = SuggestionChoice::Text { text: text.into() };
            (label.to_owned(), detail.to_owned(), choice)
        };
        let link = |target: &str| TypedStart::Link {
            target: target.into(),
        };
        assert_eq!(suggest(link("pla")), [entry("Plan", "Work", "[[Plan]]")]);
        assert_eq!(
            suggest(link("shi")),
            [entry("Ship", "Work/Plan", "[[Plan|Ship]]")]
        );
        assert_eq!(
            suggest(link("Plan#fir")),
            [entry("First day", "H2", "[[Plan#First day]]")]
        );
        let tag = TypedStart::Tag {
            query: "boat".into(),
        };
        assert_eq!(suggest(tag), [entry("travel/boat", "1", "#travel/boat ")]);
    }
}
