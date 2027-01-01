//! The list of all emoji, with names and search, for any app that lets a person pick one.

use std::{ops::Range, sync::LazyLock};

use unicode_properties::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;

/// Written by `generate.ts` from the data of Unicode.
const FILE: &str = include_str!("../assets/emoji.txt");
const TITLE: &str = "# ";
/// What a digit, `#` or `*` ends with when it is an emoji.
const KEYCAP: char = '\u{20e3}';

static LIST: LazyLock<EmojiList> = LazyLock::new(|| EmojiList::read(FILE));

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u8, u8);

impl Version {
    /// The emoji of this version are on every system that the app runs on.
    pub const EVERYWHERE: Self = Self(13, 0);
    pub const LATEST: Self = Self(u8::MAX, 0);

    fn read(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        Some(Self(major.parse().ok()?, minor.parse().ok()?))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Emoji {
    pub text: &'static str,
    pub name: &'static str,
    keywords: &'static str,
    pub version: Version,
}

/// How well an emoji fits what the user typed, the best first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Fit {
    Name,
    WordOfName,
    Keyword,
    Inside,
}

impl Emoji {
    fn read(line: &'static str) -> Option<Self> {
        let mut parts = line.split('\t');
        Some(Self {
            text: parts.next()?,
            version: Version::read(parts.next()?)?,
            name: parts.next()?,
            keywords: parts.next()?,
        })
    }

    /// `None` when a word of the query is nowhere in it.
    fn fit(&self, query: &str) -> Option<Fit> {
        let name = self.name.to_lowercase();
        if name.starts_with(query) {
            return Some(Fit::Name);
        }
        let starts = |words: &str, word: &str| {
            let mut words = words.split(|letter: char| !letter.is_alphanumeric());
            words.any(|known| known.starts_with(word))
        };
        let fits = query.split_whitespace().map(|word| {
            if starts(&name, word) {
                Some(Fit::WordOfName)
            } else if starts(self.keywords, word) {
                Some(Fit::Keyword)
            } else {
                (name.contains(word) || self.keywords.contains(word)).then_some(Fit::Inside)
            }
        });
        fits.collect::<Option<Vec<_>>>()?.into_iter().max()
    }
}

struct Group {
    title: &'static str,
    emoji: Range<usize>,
}

struct EmojiList {
    emoji: Vec<Emoji>,
    groups: Vec<Group>,
}

impl EmojiList {
    fn read(file: &'static str) -> Self {
        let mut emoji = Vec::new();
        let mut groups: Vec<Group> = Vec::new();
        for line in file.lines() {
            if let Some(title) = line.strip_prefix(TITLE) {
                groups.push(Group {
                    title,
                    emoji: emoji.len()..emoji.len(),
                });
            } else if let Some(read) = Emoji::read(line) {
                emoji.push(read);
                if let Some(group) = groups.last_mut() {
                    group.emoji.end = emoji.len();
                }
            }
        }
        Self { emoji, groups }
    }

    fn find(&self, text: &str) -> Option<&Emoji> {
        self.emoji.iter().find(|emoji| emoji.text == text)
    }
}

fn shown(emoji: &'static [Emoji], newest: Version) -> impl Iterator<Item = &'static Emoji> {
    emoji.iter().filter(move |emoji| emoji.version <= newest)
}

/// The emoji of each group, by its title, without those that came after a version.
pub fn groups(newest: Version) -> impl Iterator<Item = (&'static str, Vec<&'static Emoji>)> {
    let groups = LIST.groups.iter();
    groups.map(move |group| {
        let emoji = &LIST.emoji[group.emoji.clone()];
        (group.title, shown(emoji, newest).collect())
    })
}

pub fn all(newest: Version) -> Vec<&'static Emoji> {
    shown(&LIST.emoji, newest).collect()
}

/// The best fits first.
pub fn search(query: &str, newest: Version) -> Vec<&'static Emoji> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = shown(&LIST.emoji, newest)
        .filter_map(|emoji| Some((emoji.fit(&query)?, emoji)))
        .collect();
    found.sort_by_key(|(fit, _)| *fit);
    found.into_iter().map(|(_, emoji)| emoji).collect()
}

/// What an emoji is called. One with a color of skin has the name of the one without.
pub fn name(text: &str) -> Option<&'static str> {
    let list = &*LIST;
    let found = list.find(text).or_else(|| {
        let is_tone = |letter: &char| ('\u{1f3fb}'..='\u{1f3ff}').contains(letter);
        let plain: String = text.chars().filter(|letter| !is_tone(letter)).collect();
        list.find(&plain)
    });
    found.map(|emoji| emoji.name)
}

/// The text without the blanks around it, when it is exactly one emoji.
pub fn parse_emoji(text: &str) -> Option<&str> {
    let text = text.trim();
    let first = text.chars().next()?;
    let is_emoji = first.is_emoji_char() && (!first.is_ascii() || text.ends_with(KEYCAP));
    let is_one = text.graphemes(true).nth(1).is_none();
    ((is_emoji && is_one) || LIST.find(text).is_some()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_emoji_of_the_list_can_be_the_icon_of_a_note() {
        let lines = FILE.lines().filter(|line| !line.starts_with(TITLE));
        assert_eq!(LIST.emoji.len(), lines.count());
        assert_eq!(LIST.groups.len(), 8);
        for emoji in &LIST.emoji {
            assert_eq!(parse_emoji(emoji.text), Some(emoji.text));
        }
    }

    #[test]
    fn only_one_emoji_and_nothing_else_is_read() {
        for text in ["👩‍💻", "🇧🇷", "❤️", "1️⃣", "👍🏽", " 🚀 "] {
            assert!(parse_emoji(text).is_some(), "{text}");
        }
        for text in ["", "1", "🚀🚀", "a🚀", "é"] {
            assert!(parse_emoji(text).is_none(), "{text}");
        }
    }

    #[test]
    fn a_search_finds_names_before_keywords() {
        let first = |query| search(query, Version::LATEST)[0].text;
        assert_eq!(first("rocket"), "🚀");
        assert_eq!(first(" Red Heart"), "❤️");
        assert_eq!(first("launch"), "🚀");
        assert!(search("no such emoji", Version::LATEST).is_empty());
    }
}
