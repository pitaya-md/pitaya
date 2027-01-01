use super::{Grammar, Language, Scanner, Token};

impl Scanner<'_> {
    pub(super) fn markup(&mut self) {
        while let Some(character) = self.peek() {
            let rest = self.rest();
            if rest.starts_with("<!--") {
                self.take(self.len_through(4, "-->"), Token::Comment);
            } else if rest.starts_with("<!") || rest.starts_with("<?") {
                self.take(self.len_through(2, ">"), Token::Meta);
            } else if character == '<' {
                self.tag();
            } else if character == '&' {
                let len = rest.find(';').map_or(0, |end| end + 1);
                let is_entity = rest[1..len.max(1)]
                    .trim_end_matches(';')
                    .chars()
                    .all(|part| part.is_ascii_alphanumeric() || part == '#');
                if len > 2 && is_entity {
                    self.take(len, Token::Number);
                } else {
                    self.skip(1);
                }
            } else {
                let len = rest[character.len_utf8()..].find(['<', '&']);
                self.skip(len.map_or(rest.len(), |len| character.len_utf8() + len));
            }
        }
    }

    fn tag(&mut self) {
        self.skip(1);
        let is_closing = self.rest().starts_with('/');
        self.skip(usize::from(is_closing));
        let start = self.at;
        self.skip_while(is_name);
        let name = &self.text[start..self.at];
        if name.is_empty() {
            return;
        }
        self.push(start, Token::Keyword);
        while let Some(character) = self.peek() {
            let start = self.at;
            match character {
                '>' => {
                    self.skip(1);
                    break;
                }
                '<' => return,
                '"' | '\'' => {
                    let quote = if character == '"' { "\"" } else { "'" };
                    self.take(self.len_through(1, quote), Token::String);
                }
                _ if is_name(character) => {
                    self.skip_while(is_name);
                    self.push(start, Token::Property);
                }
                _ => self.skip_character(),
            }
        }
        if !is_closing {
            self.embedded(name);
        }
    }

    /// Reads what is inside of a script or a style sheet in its own language.
    fn embedded(&mut self, tag: &str) {
        let (closing, language) = match tag {
            "script" => ("</script", "js"),
            "style" => ("</style", "css"),
            _ => return,
        };
        let Some(language) = Language::named(language) else {
            return;
        };
        let rest = self.rest();
        let len = rest.find(closing).unwrap_or(rest.len());
        let end = std::mem::replace(&mut self.end, self.at + len);
        if !matches!(language.grammar, Grammar::Markup) {
            self.scan(&language.grammar);
        }
        self.at = self.end;
        self.end = end;
    }
}

fn is_name(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '-' | '_' | ':' | '.' | '@')
}
