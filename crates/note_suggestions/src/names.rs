use std::collections::BTreeSet;

use gpui::{App, Entity, Task};
use live_index::LiveIndex;
use markdown_ui::{Accept, SuggestionSource, Suggestions, Typed};
use sync_ui::{VaultSync, member_name};
use ui::IconName;
use workspace::OpenVault;

use crate::found::{Found, Look, search};

const MOST_TAGS: usize = 20;
const MOST_PEOPLE: usize = 8;

/// The tags of the vault, after `#` and one character of the tag.
pub struct Tags {
    index: Entity<LiveIndex>,
}

impl Tags {
    pub fn new(index: Entity<LiveIndex>) -> Self {
        Self { index }
    }
}

impl SuggestionSource for Tags {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        let is_part = |part: char| part.is_alphanumeric() || matches!(part, '-' | '_' | '/');
        let range = typed.word('#', is_part).filter(|range| range.len() > 1);
        let (Some(range), Some(notes)) = (range, self.index.read(cx).snapshot().cloned()) else {
            return Task::ready(None);
        };
        let query = typed.text().slice(range.start + 1..range.end).into_owned();
        let look = Look {
            range,
            // A finished tag is often the end of a line.
            selects_first: false,
        };
        let find = move |cancel: &_| {
            let tags = notes.suggest_tags(&query, MOST_TAGS, cancel)?;
            let is_done = matches!(tags.as_slice(), [tag] if tag.tag == query);
            let tags = tags.into_iter().filter(|_| !is_done);
            let found = tags.map(|tag| Found {
                label: tag.tag.to_owned(),
                highlights: tag.ranges,
                detail: Some(tag.count.to_string()),
                icon: Some(IconName::Tag.into()),
                taken: tag.tag.to_owned(),
            });
            Ok(found.collect())
        };
        search(look, find, |tag| Accept::Insert(format!("#{tag} ")), cx)
    }
}

/// The members of the vault and everyone whom a note mentions, after `@`.
pub struct People {
    vault: Entity<OpenVault>,
    index: Entity<LiveIndex>,
}

impl People {
    pub fn new(index: Entity<LiveIndex>, vault: Entity<OpenVault>) -> Self {
        Self { vault, index }
    }
}

impl SuggestionSource for People {
    fn suggest(&self, typed: &Typed, cx: &mut App) -> Task<Option<Suggestions>> {
        let is_part = |part: char| !part.is_whitespace() && !matches!(part, '@' | '[' | ']');
        let (Some(range), Some(notes)) = (
            typed.word('@', is_part),
            self.index.read(cx).snapshot().cloned(),
        ) else {
            return Task::ready(None);
        };
        let sync = VaultSync::of_config(self.vault.read(cx).config(), cx);
        let members: BTreeSet<_> = sync
            .iter()
            .flat_map(|sync| sync.read(cx).members())
            .map(|member| member_name(member).replace(['[', ']'], ""))
            .collect();
        let members: Vec<_> = members.into_iter().collect();
        let query = typed.text().slice(range.start + 1..range.end).into_owned();
        let look = Look {
            range,
            selects_first: true,
        };
        let find = move |cancel: &_| {
            let people = notes.suggest_people(&query, &members, MOST_PEOPLE, cancel)?;
            let found = people.into_iter().map(|person| Found {
                label: person.name.to_owned(),
                highlights: person.ranges,
                detail: None,
                icon: Some(IconName::Mention.into()),
                taken: person.name.to_owned(),
            });
            Ok(found.collect())
        };
        let accept = |name| Accept::Insert(format!("@[[{name}]] "));
        search(look, find, accept, cx)
    }
}
