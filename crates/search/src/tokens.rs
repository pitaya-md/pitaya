use std::ops::Range;

use unicode_normalization::char::is_combining_mark;
use unicode_properties::UnicodeEmoji;

use crate::fold::fold_char;

/// One less than the bits of a word, for the typo matcher.
pub(crate) const MAX_TERM_CHARS: usize = 63;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Token {
    pub term: String,
    pub range: Range<usize>,
}

/// Visits every word as the index stores it, in lower case and without accents, with its place in
/// the text.
pub fn for_each_token(text: &str, mut visit: impl FnMut(&str, Range<usize>)) {
    let mut term = String::new();
    let mut offset = 0;
    while let Some((start, first)) = next_word(text, offset) {
        let end = if is_unspaced(first) {
            start + first.len_utf8()
        } else {
            word_end(text, start)
        };
        term.clear();
        fold_term(&text[start..end], &mut term);
        if !term.is_empty() {
            visit(&term, start..end);
        }
        offset = end;
    }
}

pub(crate) fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    for_each_token(text, |term, range| {
        tokens.push(Token {
            term: term.to_owned(),
            range,
        });
    });
    tokens
}

fn next_word(text: &str, mut offset: usize) -> Option<(usize, char)> {
    loop {
        let rest = &text.as_bytes()[offset..];
        offset += rest
            .iter()
            .position(|byte| !byte.is_ascii() || byte.is_ascii_alphanumeric())?;
        let character = text[offset..].chars().next()?;
        if is_word(character) {
            return Some((offset, character));
        }
        offset += character.len_utf8();
    }
}

fn word_end(text: &str, start: usize) -> usize {
    let bytes = &text.as_bytes()[start..];
    let ascii = bytes.iter().position(|byte| !byte.is_ascii_alphanumeric());
    let ascii = ascii.map_or(text.len(), |length| start + length);
    let word = text[ascii..]
        .find(|character| !is_word(character) || is_unspaced(character))
        .map_or(text.len(), |length| ascii + length);
    let rest = &text[word..];
    let plus = rest.len() - rest.trim_start_matches('+').len();
    if matches!(plus, 1 | 2) && !rest[plus..].starts_with(is_word) {
        word + plus
    } else {
        word
    }
}

fn fold_term(word: &str, term: &mut String) {
    if word.is_ascii() {
        term.push_str(&word[..word.len().min(MAX_TERM_CHARS)]);
        term.make_ascii_lowercase();
        return;
    }
    let mut remaining = MAX_TERM_CHARS;
    for character in word.chars() {
        fold_char(character, |folded| {
            if remaining > 0 {
                term.push(folded);
                remaining -= 1;
            }
        });
        if remaining == 0 {
            return;
        }
    }
}

fn is_word(character: char) -> bool {
    if character.is_ascii() {
        character.is_ascii_alphanumeric()
    } else {
        character.is_alphanumeric()
            || (is_combining_mark(character) && !is_presentation(character))
            || is_emoji(character)
    }
}

fn is_unspaced(character: char) -> bool {
    matches!(character,
        '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{4dbf}'
        | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}'
        | '\u{20000}'..='\u{3ffff}')
        || is_emoji(character)
}

/// Marks that only choose how the character before them is drawn.
fn is_presentation(character: char) -> bool {
    matches!(character, '\u{fe00}'..='\u{fe0f}' | '\u{20e3}')
}

/// Skin tones are left out, so that an emoji is found in every tone.
fn is_emoji(character: char) -> bool {
    !character.is_ascii()
        && !matches!(character, '\u{1f3fb}'..='\u{1f3ff}')
        && character.is_emoji_char()
}
