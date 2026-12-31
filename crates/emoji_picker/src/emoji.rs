use std::{ops::Range, sync::LazyLock};

use gpui::{App, Global, SharedString, Window};
use ui::IconName;
use unicode_properties::UnicodeEmoji;
use unicode_segmentation::UnicodeSegmentation;

/// Written by `generate.ts` from the data of Unicode.
const FILE: &str = include_str!("../assets/emoji.txt");
const TITLE: &str = "# ";
/// What a digit, `#` or `*` ends with when it is an emoji.
const KEYCAP: char = '\u{20e3}';
/// The emoji of this version are on every system that the app runs on.
const OLDEST_CHECKED: Version = Version(13, 0);

static LIST: LazyLock<EmojiList> = LazyLock::new(|| EmojiList::read(FILE));

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Version(u8, u8);

impl Version {
    fn read(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        Some(Self(major.parse().ok()?, minor.parse().ok()?))
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Emoji {
    pub text: &'static str,
    pub name: &'static str,
    keywords: &'static str,
    version: Version,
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

pub(crate) struct Group {
    pub title: &'static str,
    pub icon: IconName,
    emoji: Range<usize>,
}

pub(crate) struct EmojiList {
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
                    icon: icon(title),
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

fn icon(title: &str) -> IconName {
    match title {
        "Animals & Nature" => IconName::Paw,
        "Food & Drink" => IconName::Utensils,
        "Travel & Places" => IconName::Car,
        "Activities" => IconName::Dumbbell,
        "Objects" => IconName::Bulb,
        "Symbols" => IconName::Hash,
        "Flags" => IconName::Flag,
        _ => IconName::FaceSmile,
    }
}

/// The newest version of emoji that the fonts here can draw.
struct Newest(Version);

impl Global for Newest {}

/// The emoji that show here. A font from before the latest version of Unicode lacks some.
#[derive(Clone, Copy)]
pub(crate) struct Drawn(Version);

impl Drawn {
    pub fn here(window: &Window, cx: &mut App) -> Self {
        if let Some(newest) = cx.try_global::<Newest>() {
            return Self(newest.0);
        }
        let mut samples: Vec<&Emoji> = Vec::new();
        for emoji in &LIST.emoji {
            let is_new = samples.iter().all(|known| known.version != emoji.version);
            if emoji.version >= OLDEST_CHECKED && is_new {
                samples.push(emoji);
            }
        }
        samples.sort_by_key(|emoji| emoji.version);
        let drawn = samples
            .into_iter()
            .take_while(|emoji| ui::draws_emoji(emoji.text, window));
        let newest = drawn.last().map_or(OLDEST_CHECKED, |emoji| emoji.version);
        cx.set_global(Newest(newest));
        Self(newest)
    }

    pub fn groups(self) -> impl Iterator<Item = (&'static Group, Vec<&'static Emoji>)> {
        let groups = LIST.groups.iter();
        groups.map(move |group| {
            let emoji = LIST.emoji[group.emoji.clone()].iter();
            (group, self.only(emoji).collect())
        })
    }

    pub fn all(self) -> Vec<&'static Emoji> {
        self.only(LIST.emoji.iter()).collect()
    }

    /// The best fits first.
    pub fn search(self, query: &str) -> Vec<&'static Emoji> {
        let query = query.trim().to_lowercase();
        let found = self.only(LIST.emoji.iter());
        let mut found: Vec<_> = found
            .filter_map(|emoji| Some((emoji.fit(&query)?, emoji)))
            .collect();
        found.sort_by_key(|(fit, _)| *fit);
        found.into_iter().map(|(_, emoji)| emoji).collect()
    }

    fn only(
        self,
        emoji: impl Iterator<Item = &'static Emoji>,
    ) -> impl Iterator<Item = &'static Emoji> {
        emoji.filter(move |emoji| emoji.version <= self.0)
    }
}

/// What an emoji is called. One with a color of skin has the name of the one without.
pub(crate) fn name(text: &str) -> Option<&'static str> {
    let list = &*LIST;
    let found = list.find(text).or_else(|| {
        let is_tone = |letter: &char| ('\u{1f3fb}'..='\u{1f3ff}').contains(letter);
        let plain: String = text.chars().filter(|letter| !is_tone(letter)).collect();
        list.find(&plain)
    });
    found.map(|emoji| emoji.name)
}

/// The text without the blanks around it, when it is exactly one emoji.
pub fn parse_emoji(text: &str) -> Option<SharedString> {
    let text = text.trim();
    let first = text.chars().next()?;
    let is_emoji = first.is_emoji_char() && (!first.is_ascii() || text.ends_with(KEYCAP));
    let is_one = text.graphemes(true).nth(1).is_none();
    ((is_emoji && is_one) || LIST.find(text).is_some()).then(|| text.to_owned().into())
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
            assert_eq!(parse_emoji(emoji.text).as_deref(), Some(emoji.text));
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
        let drawn = Drawn(Version(17, 0));
        let first = |query| drawn.search(query)[0].text;
        assert_eq!(first("rocket"), "🚀");
        assert_eq!(first(" Red Heart"), "❤️");
        assert_eq!(first("launch"), "🚀");
        assert!(drawn.search("no such emoji").is_empty());
    }
}
