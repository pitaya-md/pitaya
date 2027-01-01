use emoji::{Emoji, Version};
use serde::Serialize;

use crate::{CoreError, error::json};

#[derive(Serialize)]
struct Group {
    /// Empty for what a search finds.
    title: &'static str,
    emoji: Vec<Listed>,
}

#[derive(Serialize)]
struct Listed {
    text: &'static str,
    name: &'static str,
}

fn group(title: &'static str, emoji: Vec<&'static Emoji>) -> Group {
    let listed = |emoji: &Emoji| Listed {
        text: emoji.text,
        name: emoji.name,
    };
    Group {
        title,
        emoji: emoji.into_iter().map(listed).collect(),
    }
}

/// The emoji that every phone draws: all of them in groups, or the best fits for a query.
#[uniffi::export]
pub fn find_emoji(query: &str) -> Result<String, CoreError> {
    let newest = Version::EVERYWHERE;
    let groups: Vec<_> = if query.trim().is_empty() {
        let groups = emoji::groups(newest);
        groups.map(|(title, emoji)| group(title, emoji)).collect()
    } else {
        vec![group("", emoji::search(query, newest))]
    };
    json(&groups)
}
