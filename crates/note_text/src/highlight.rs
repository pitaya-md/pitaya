//! Colors for source code, from tables of what each language writes its words, strings and comments
//! with. It reads tokens and no syntax trees, so it stays small and fast and never fails.

mod code;
mod css;
mod languages;
mod markup;

pub use languages::{Language, language_label};

use std::ops::Range;

use ::css::Color;
use theme::Syntax;

/// What a stretch of code is. Themes have a color for each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Token {
    Keyword,
    String,
    Comment,
    Number,
    Function,
    Type,
    Operator,
    Property,
    Heading,
    Meta,
}

impl Token {
    pub const ALL: [Self; 10] = [
        Self::Keyword,
        Self::String,
        Self::Comment,
        Self::Number,
        Self::Function,
        Self::Type,
        Self::Operator,
        Self::Property,
        Self::Heading,
        Self::Meta,
    ];

    pub fn color(self, colors: &Syntax) -> Color {
        match self {
            Self::Keyword => colors.keyword,
            Self::String => colors.string,
            Self::Comment => colors.comment,
            Self::Number => colors.number,
            Self::Function => colors.function,
            Self::Type => colors.r#type,
            Self::Operator => colors.operator,
            Self::Property => colors.property,
            Self::Heading => colors.heading,
            Self::Meta => colors.meta,
        }
    }
}

/// How the text of a language is read.
#[derive(Clone, Copy, Debug)]
enum Grammar {
    Code(code::Rules),
    Css,
    /// HTML and XML.
    Markup,
    Diff,
}

/// The parts of `text` that have a color, in order and apart from each other.
pub fn highlight(text: &str, language: &Language) -> Vec<(Range<usize>, Token)> {
    let mut scanner = Scanner {
        text,
        at: 0,
        end: text.len(),
        tokens: Vec::new(),
    };
    scanner.scan(&language.grammar);
    scanner.tokens
}

struct Scanner<'a> {
    text: &'a str,
    at: usize,
    end: usize,
    tokens: Vec<(Range<usize>, Token)>,
}

impl<'a> Scanner<'a> {
    fn scan(&mut self, grammar: &Grammar) {
        match grammar {
            Grammar::Code(rules) => self.code(rules),
            Grammar::Css => self.css(),
            Grammar::Markup => self.markup(),
            Grammar::Diff => self.diff(),
        }
    }

    fn rest(&self) -> &'a str {
        &self.text[self.at..self.end]
    }

    fn peek(&self) -> Option<char> {
        self.rest().chars().next()
    }

    /// The character before the position.
    fn previous(&self) -> Option<char> {
        self.text[..self.at].chars().next_back()
    }

    fn skip(&mut self, len: usize) {
        self.at = (self.at + len).min(self.end);
    }

    fn skip_character(&mut self) {
        self.skip(self.peek().map_or(0, char::len_utf8));
    }

    fn skip_while(&mut self, is_wanted: impl Fn(char) -> bool) {
        let rest = self.rest();
        self.skip(rest.len() - rest.trim_start_matches(is_wanted).len());
    }

    fn push(&mut self, start: usize, token: Token) {
        if start < self.at {
            self.tokens.push((start..self.at, token));
        }
    }

    /// Takes the next `len` bytes as one token.
    fn take(&mut self, len: usize, token: Token) {
        let start = self.at;
        self.skip(len);
        self.push(start, token);
    }

    /// The length up to and with `closing`, or of everything that is left.
    fn len_through(&self, from: usize, closing: &str) -> usize {
        let rest = self.rest();
        let found = rest.get(from..).and_then(|rest| rest.find(closing));
        found.map_or(rest.len(), |index| from + index + closing.len())
    }

    fn line_len(&self) -> usize {
        let rest = self.rest();
        rest.find('\n').unwrap_or(rest.len())
    }

    /// Takes a number with its digits, separators, fraction, exponent and unit.
    fn number(&mut self) {
        let rest = self.rest();
        let mut len = 0;
        let mut characters = rest.char_indices().peekable();
        while let Some((index, character)) = characters.next() {
            let next = characters.peek().map(|(_, next)| *next);
            let is_part = match character {
                '.' => next.is_some_and(|next| next.is_ascii_digit()),
                '+' | '-' => {
                    let is_hex = rest.starts_with("0x") || rest.starts_with("0X");
                    let is_exponent = !is_hex && rest[..index].ends_with(['e', 'E']);
                    is_exponent && next.is_some_and(|next| next.is_ascii_digit())
                }
                _ => character.is_alphanumeric() || character == '_',
            };
            if !is_part {
                break;
            }
            len = index + character.len_utf8();
        }
        self.take(len, Token::Number);
    }

    fn starts_number(&self) -> bool {
        let mut next = self.rest().chars();
        match next.next() {
            Some('.') => {
                let is_range = self.previous() == Some('.');
                !is_range && next.next().is_some_and(|next| next.is_ascii_digit())
            }
            Some(first) => first.is_ascii_digit(),
            None => false,
        }
    }

    fn diff(&mut self) {
        while self.at < self.end {
            let rest = self.rest();
            let token = if ["+++", "---", "diff ", "index "]
                .iter()
                .any(|header| rest.starts_with(header))
            {
                Some(Token::Heading)
            } else {
                match rest.as_bytes()[0] {
                    b'@' => Some(Token::Meta),
                    _ => None,
                }
            };
            let len = self.line_len();
            match token {
                Some(token) => self.take(len, token),
                None => self.skip(len),
            }
            self.skip(1);
        }
    }
}
