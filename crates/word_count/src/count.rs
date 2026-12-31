use std::{
    borrow::Cow,
    fmt::{self, Display, Formatter},
    ops::Add,
};

use markdown::Frontmatter;
use unicode_segmentation::UnicodeSegmentation;

/// How much there is to read in a text, without the marks of Markdown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    pub words: usize,
    /// With blanks and without line breaks.
    pub characters: usize,
}

impl Count {
    /// Counts a note. Its properties are not part of the text.
    pub fn of_note(source: &str) -> Self {
        let start = Frontmatter::read(source).map_or(0, |properties| properties.range().end);
        Self::of(&source[start..])
    }

    /// Counts a part of a note.
    pub fn of(source: &str) -> Self {
        let text = search::plain_text(&without_drawings(source));
        let characters = match text.is_ascii() {
            true => text.bytes().filter(|byte| !is_break(*byte)).count(),
            false => {
                let characters = text.graphemes(true);
                characters
                    .filter(|character| !character.bytes().all(is_break))
                    .count()
            }
        };
        Self {
            words: words(&text),
            characters,
        }
    }
}

/// A drawing shows as a picture, and its code is nothing to read.
fn without_drawings(source: &str) -> Cow<'_, str> {
    if !drawing::can_have_drawings(source) {
        return source.into();
    }
    let mut text = String::with_capacity(source.len());
    let mut open: Option<(&str, bool)> = None;
    for line in source.split_inclusive('\n') {
        let content = line.trim();
        let info = content.trim_start_matches('`');
        let fence = &content[..content.len() - info.len()];
        let is_drawing = open.is_some_and(|(_, is_drawing)| is_drawing);
        match open {
            Some((opening, _)) if fence.len() >= opening.len() && info.is_empty() => open = None,
            None if fence.len() >= 3 && !info.contains('`') => {
                let language = info.split_whitespace().next();
                let is_drawing = language.is_some_and(drawing::is_drawing);
                open = Some((fence, is_drawing));
                if is_drawing {
                    continue;
                }
            }
            _ => {}
        }
        if !is_drawing {
            text.push_str(line);
        }
    }
    text.into()
}

impl Add for Count {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self {
            words: self.words + other.words,
            characters: self.characters + other.characters,
        }
    }
}

fn is_break(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r')
}

/// A word is a run of letters and digits. An apostrophe or a hyphen between two of them joins
/// them, as in `don't` and `well-known`.
fn words(text: &str) -> usize {
    let mut words = 0;
    let mut is_in_word = false;
    let mut has_joint = false;
    for letter in text.chars() {
        if letter.is_alphanumeric() || is_mark(letter) && is_in_word && !has_joint {
            if !is_in_word && !has_joint {
                words += 1;
            }
            (is_in_word, has_joint) = (true, false);
        } else {
            has_joint = is_in_word && matches!(letter, '\'' | '’' | '-');
            is_in_word = false;
        }
    }
    words
}

/// An accent that stands on its own after its letter, as in the file names of a Mac.
fn is_mark(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}')
}

/// `1234567` as `1,234,567`.
fn grouped(number: usize) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

impl Display for Count {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        let ending = |number| if number == 1 { "" } else { "s" };
        let Self { words, characters } = *self;
        write!(formatter, "{} word{}", grouped(words), ending(words))?;
        let ending = ending(characters);
        write!(formatter, " · {} character{ending}", grouped(characters))
    }
}
