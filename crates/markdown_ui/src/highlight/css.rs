use super::{Scanner, Token, code::Quote};

impl Scanner<'_> {
    /// Reads rules and declarations one by one. What comes before `{` is a selector.
    pub(super) fn css(&mut self) {
        let mut is_selector = self.is_css_selector();
        while let Some(character) = self.peek() {
            let rest = self.rest();
            let start = self.at;
            match character {
                '{' | '}' | ';' => {
                    self.skip(1);
                    is_selector = self.is_css_selector();
                }
                '/' if rest.starts_with("/*") => {
                    self.take(self.len_through(2, "*/"), Token::Comment);
                }
                '/' if rest.starts_with("//") => self.take(self.line_len(), Token::Comment),
                '"' | '\'' => {
                    let quote = Quote::plain(if character == '"' { "\"" } else { "'" });
                    self.take(quote.len(rest), Token::String);
                }
                '@' | '$' => {
                    self.skip(1);
                    self.skip_while(is_name);
                    let is_rule = character == '@';
                    self.push(
                        start,
                        if is_rule {
                            Token::Keyword
                        } else {
                            Token::Property
                        },
                    );
                }
                '#' if !is_selector => {
                    self.skip(1);
                    self.skip_while(is_name);
                    self.push(start, Token::Number);
                }
                '!' => {
                    self.skip(1);
                    self.skip_while(is_name);
                    self.push(start, Token::Keyword);
                }
                _ if !is_selector && self.starts_number() => {
                    self.number();
                    if self.rest().starts_with('%') {
                        self.skip(1);
                        self.extend_last();
                    }
                }
                _ if is_name(character) => {
                    self.skip_while(is_name);
                    let after = self.rest();
                    let token = if is_selector {
                        Some(Token::Type)
                    } else if after.starts_with('(') {
                        Some(Token::Function)
                    } else if after.trim_start().starts_with(':')
                        || self.text[start..].starts_with("--")
                    {
                        Some(Token::Property)
                    } else {
                        None
                    };
                    if let Some(token) = token {
                        self.push(start, token);
                    }
                }
                _ => self.skip_character(),
            }
        }
    }

    fn is_css_selector(&self) -> bool {
        let rest = self.rest();
        let end = rest.find(['{', ';', '}']);
        let is_block = end.is_some_and(|end| rest[end..].starts_with('{'));
        is_block && !rest.trim_start().starts_with('@')
    }

    fn extend_last(&mut self) {
        let at = self.at;
        if let Some((range, _)) = self.tokens.last_mut() {
            range.end = at;
        }
    }
}

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '-' | '_')
}
