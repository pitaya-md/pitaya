use super::{Scanner, Token};

/// What a language looks like, word by word.
#[derive(Clone, Copy, Debug)]
pub(super) struct Rules {
    pub line_comments: &'static [&'static str],
    pub block_comment: Option<(&'static str, &'static str)>,
    pub nests_comments: bool,
    /// Those that start with another one come first.
    pub quotes: &'static [Quote],
    pub keywords: &'static [&'static str],
    /// Words that stand for a value, such as `true`.
    pub literals: &'static [&'static str],
    pub types: &'static [&'static str],
    pub ignores_case: bool,
    /// Characters in words besides letters, digits and `_`.
    pub word_characters: &'static [char],
    /// Characters that give the word after them a meaning.
    pub sigils: &'static [(char, Token)],
    pub keys: Keys,
    /// Whether a word that starts with a capital letter is a type.
    pub capitals_are_types: bool,
    /// Whether the first word of a command is a function.
    pub has_commands: bool,
    pub extra: Extra,
}

/// What only some languages have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Extra {
    None,
    /// `'a` next to `'a'`, `#[attribute]` and `macro!`.
    Rust,
    /// `/regular expressions/`.
    JavaScript,
    /// Letters before a string, as in `f"text"`.
    Python,
}

/// Which names are the keys of a value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Keys {
    /// Names after a dot.
    Members,
    /// Strings before a colon.
    Json,
    /// Everything before the first colon of a line.
    Yaml,
    /// Everything before the first equals sign of a line. `[Lines like this]` are headings.
    Toml,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Quote {
    pub opening: &'static str,
    pub closing: &'static str,
    pub has_escapes: bool,
    pub spans_lines: bool,
}

/// The word after one of these names a function.
const FUNCTION_KEYWORDS: &[&str] = &["def", "fn", "fun", "func", "function"];

impl Rules {
    pub const EMPTY: Self = Self {
        line_comments: &[],
        block_comment: None,
        nests_comments: false,
        quotes: &[],
        keywords: &[],
        literals: &["true", "false", "null"],
        types: &[],
        ignores_case: false,
        word_characters: &[],
        sigils: &[],
        keys: Keys::Members,
        capitals_are_types: true,
        has_commands: false,
        extra: Extra::None,
    };

    fn is_word(&self, character: char) -> bool {
        character.is_alphanumeric() || character == '_' || self.word_characters.contains(&character)
    }

    fn has(&self, words: &[&str], word: &str) -> bool {
        if self.ignores_case {
            words.iter().any(|known| known.eq_ignore_ascii_case(word))
        } else {
            words.contains(&word)
        }
    }
}

impl Scanner<'_> {
    pub(super) fn code(&mut self, rules: &Rules) {
        let mut starts_line = true;
        let mut starts_command = true;
        while let Some(character) = self.peek() {
            if starts_line {
                starts_line = false;
                self.line_start(rules);
                continue;
            }
            let start = self.at;
            if character == '\n' {
                self.skip(1);
                starts_line = true;
                starts_command = true;
            } else if character.is_whitespace() {
                self.skip_while(|next| next != '\n' && next.is_whitespace());
            } else if self.comment(rules)
                || self.string(rules)
                || self.extra(rules)
                || self.sigil(rules)
            {
                starts_command = false;
            } else if self.starts_number() {
                self.number();
                starts_command = false;
            } else if rules.is_word(character) {
                self.word(rules, starts_command);
                starts_command = false;
            } else if is_operator(character) {
                self.operator(rules);
                starts_command = self.text[start..self.at].ends_with(['|', '&']);
            } else {
                self.skip_character();
                starts_command = matches!(character, ';' | '(' | '`' | '{');
            }
        }
    }

    /// Reads the key or the heading that a line of data can start with.
    fn line_start(&mut self, rules: &Rules) {
        let line = &self.rest()[..self.line_len()];
        let indent = line.len() - line.trim_start().len();
        let text = line.trim();
        let separator = match rules.keys {
            Keys::Members | Keys::Json => return,
            Keys::Toml if text.starts_with('[') => {
                self.skip(indent);
                let len = text.find(']').map_or(text.len(), |index| index + 1);
                let len = len + usize::from(text[len..].starts_with(']'));
                self.take(len, Token::Heading);
                return;
            }
            Keys::Toml => '=',
            Keys::Yaml => ':',
        };
        let mut start = indent;
        while rules.keys == Keys::Yaml && line[start..].starts_with("- ") {
            let item = &line[start + 1..];
            start = line.len() - item.trim_start().len();
        }
        let key = &line[start..];
        if key.starts_with(['#', ';', '"', '\'', '{', '[']) {
            return;
        }
        let separators = key.match_indices(separator).map(|(index, _)| index);
        let end = separators.into_iter().find(|index| {
            let after = &key[index + 1..];
            separator != ':' || after.is_empty() || after.starts_with([' ', '\t', '\r'])
        });
        if let Some(end) = end {
            self.skip(start);
            self.take(key[..end].trim_end().len(), Token::Property);
        }
    }

    fn comment(&mut self, rules: &Rules) -> bool {
        let rest = self.rest();
        if let Some((opening, closing)) = rules.block_comment
            && rest.starts_with(opening)
        {
            let len = if rules.nests_comments {
                nested_len(rest, opening, closing)
            } else {
                self.len_through(opening.len(), closing)
            };
            self.take(len, Token::Comment);
            return true;
        }
        let marker = rules
            .line_comments
            .iter()
            .find(|marker| rest.starts_with(**marker));
        // In a shell and in YAML, `#` inside of a word is a part of it.
        let is_apart = || {
            let is_dense = !rules.has_commands && rules.keys != Keys::Yaml;
            is_dense
                || self
                    .previous()
                    .is_none_or(|before| before.is_whitespace() || before == ';')
        };
        if marker.is_none() || !is_apart() {
            return false;
        }
        self.take(self.line_len(), Token::Comment);
        true
    }

    fn string(&mut self, rules: &Rules) -> bool {
        let rest = self.rest();
        let prefix = if rules.extra == Extra::Python {
            let letters = rest.len()
                - rest
                    .trim_start_matches(['f', 'r', 'b', 'u', 'F', 'R', 'B', 'U'])
                    .len();
            if letters <= 2 { letters } else { 0 }
        } else {
            0
        };
        let quoted = &rest[prefix..];
        let Some(quote) = rules
            .quotes
            .iter()
            .find(|quote| quoted.starts_with(quote.opening))
        else {
            return false;
        };
        let len = prefix + quote.len(quoted);
        let is_key = rules.keys == Keys::Json && rest[len..].trim_start().starts_with(':');
        self.take(
            len,
            if is_key {
                Token::Property
            } else {
                Token::String
            },
        );
        true
    }

    fn extra(&mut self, rules: &Rules) -> bool {
        let rest = self.rest();
        match rules.extra {
            Extra::Rust if rest.starts_with('\'') => {
                let mut characters = rest[1..].chars();
                let first = characters.next();
                if first == Some('\\') {
                    let len = Quote::plain("'").len(rest);
                    self.take(len, Token::String);
                } else if characters.next() == Some('\'') {
                    self.take(2 + first.map_or(0, char::len_utf8), Token::String);
                } else {
                    let start = self.at;
                    self.skip(1);
                    self.skip_while(|next| rules.is_word(next));
                    self.push(start, Token::Type);
                }
                true
            }
            Extra::Rust if rest.starts_with("#[") || rest.starts_with("#![") => {
                self.take(nested_len(rest, "[", "]"), Token::Meta);
                true
            }
            Extra::JavaScript if rest.starts_with('/') && self.can_start_expression() => {
                match expression_len(&rest[..self.line_len()]) {
                    Some(len) => {
                        self.take(len, Token::String);
                        true
                    }
                    None => false,
                }
            }
            _ => false,
        }
    }

    /// Whether a value can stand here, so that a slash does not divide.
    fn can_start_expression(&self) -> bool {
        let before = self.text[..self.at].trim_end();
        let after_keyword = self
            .tokens
            .last()
            .is_some_and(|(range, token)| range.end == before.len() && *token == Token::Keyword);
        after_keyword
            || before.is_empty()
            || before.ends_with(|last| "(,=:[!&|?{};+-*%<>~^".contains(last))
    }

    fn sigil(&mut self, rules: &Rules) -> bool {
        let rest = self.rest();
        let Some((sigil, token)) = rules
            .sigils
            .iter()
            .find(|(sigil, _)| rest.starts_with(*sigil))
        else {
            return false;
        };
        let after = &rest[sigil.len_utf8()..];
        let is_name = |next: char| next.is_alphanumeric() || next == '_';
        if *sigil == '$' && after.starts_with('{') {
            self.take(self.len_through(1, "}").min(self.line_len()), *token);
            return true;
        }
        let word = after.len() - after.trim_start_matches(is_name).len();
        let is_apart = *sigil != ':' || self.previous() != Some(':');
        if word == 0 || !is_apart {
            return false;
        }
        self.take(sigil.len_utf8() + word, *token);
        true
    }

    fn word(&mut self, rules: &Rules, starts_command: bool) {
        let start = self.at;
        let is_member = self.previous() == Some('.') && !self.text[..start].ends_with("..");
        self.skip_while(|next| rules.is_word(next));
        let word = &self.text[start..self.at];
        let is_defined = self.tokens.last().is_some_and(|(before, _)| {
            self.text[before.end..start].trim().is_empty()
                && FUNCTION_KEYWORDS.contains(&&self.text[before.clone()])
        });
        let rest = self.rest();
        if rules.extra == Extra::Rust && rest.starts_with('!') && !rest.starts_with("!=") {
            self.skip(1);
            self.push(start, Token::Function);
            return;
        }
        let is_data = rules.keys != Keys::Members;
        let token = if !is_member && rules.has(rules.keywords, word) {
            Some(Token::Keyword)
        } else if !is_member && rules.has(rules.literals, word) {
            Some(Token::Number)
        } else if !is_member && rules.has(rules.types, word) {
            Some(Token::Type)
        } else if is_data {
            None
        } else if rest.starts_with('(') || is_defined || rules.has_commands && starts_command {
            Some(Token::Function)
        } else if rules.capitals_are_types && word.starts_with(char::is_uppercase) {
            let is_constant = word.len() > 1 && !word.contains(char::is_lowercase);
            Some(if is_constant {
                Token::Number
            } else {
                Token::Type
            })
        } else if is_member {
            Some(Token::Property)
        } else {
            None
        };
        if let Some(token) = token {
            self.push(start, token);
        }
    }

    fn operator(&mut self, rules: &Rules) {
        let start = self.at;
        self.skip_character();
        while self.peek().is_some_and(is_operator) && !self.starts_comment(rules) {
            self.skip_character();
        }
        self.push(start, Token::Operator);
    }

    fn starts_comment(&self, rules: &Rules) -> bool {
        let rest = self.rest();
        let block = rules.block_comment.map(|(opening, _)| opening);
        let mut markers = rules.line_comments.iter().copied().chain(block);
        markers.any(|marker| rest.starts_with(marker))
    }
}

impl Quote {
    pub const fn new(opening: &'static str, closing: &'static str) -> Self {
        Self {
            opening,
            closing,
            has_escapes: false,
            spans_lines: true,
        }
    }

    /// The same marks on both sides, on one line, with escapes.
    pub const fn plain(quote: &'static str) -> Self {
        Self {
            opening: quote,
            closing: quote,
            has_escapes: true,
            spans_lines: false,
        }
    }

    pub const fn over_lines(quote: &'static str) -> Self {
        Self {
            opening: quote,
            closing: quote,
            has_escapes: true,
            spans_lines: true,
        }
    }

    /// The length of the string that `text` starts with. One that is not closed ends with its line
    /// or with the text.
    pub fn len(&self, text: &str) -> usize {
        let mut at = self.opening.len();
        while let Some(character) = text[at..].chars().next() {
            if text[at..].starts_with(self.closing) {
                return at + self.closing.len();
            }
            if character == '\n' && !self.spans_lines {
                return at;
            }
            at += character.len_utf8();
            if character == '\\' && self.has_escapes {
                at += text[at..].chars().next().map_or(0, char::len_utf8);
            }
        }
        text.len()
    }
}

fn is_operator(character: char) -> bool {
    "+-*/%=<>!&|^~".contains(character)
}

/// The length through the end that belongs to the first `opening`.
fn nested_len(text: &str, opening: &str, closing: &str) -> usize {
    let mut depth = 0usize;
    let mut at = 0;
    while let Some(character) = text[at..].chars().next() {
        let rest = &text[at..];
        if rest.starts_with(opening) {
            depth += 1;
            at += opening.len();
        } else if depth > 0 && rest.starts_with(closing) {
            depth -= 1;
            at += closing.len();
            if depth == 0 {
                return at;
            }
        } else {
            at += character.len_utf8();
        }
    }
    text.len()
}

/// The length of a regular expression with its flags, when `line` starts with one.
fn expression_len(line: &str) -> Option<usize> {
    let mut is_in_class = false;
    let mut characters = line.char_indices().skip(1);
    while let Some((index, character)) = characters.next() {
        match character {
            '\\' => {
                characters.next();
            }
            '[' => is_in_class = true,
            ']' => is_in_class = false,
            '/' if !is_in_class => {
                let flags = &line[index + 1..];
                let after = flags.trim_start_matches(|flag: char| flag.is_ascii_lowercase());
                return Some(line.len() - after.len());
            }
            _ => {}
        }
    }
    None
}
