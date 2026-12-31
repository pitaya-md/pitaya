use std::ops::Range;
use std::sync::Arc;

use cssparser::{BasicParseErrorKind, ParseError, Parser, Token};

use super::CustomProperties;
use crate::Issue;
use crate::diagnostic::Parse;

#[derive(Clone, Debug)]
pub(crate) struct Template {
    text: Arc<str>,
    references: Arc<[Reference]>,
}

#[derive(Debug)]
struct Reference {
    range: Range<usize>,
    name: Arc<str>,
    fallback: Option<Fallback>,
}

#[derive(Debug)]
struct Fallback {
    range: Range<usize>,
    references: Vec<Reference>,
}

impl Template {
    pub(crate) fn parse(input: &mut Parser<'_>) -> Parse<Self> {
        Self::parse_value(input, true)
    }

    /// Reads the rest of the input as the value of any other property. A brace means that this is
    /// a nested rule instead, so reading stops there rather than at the end of the parent rule.
    pub(crate) fn parse_without_braces(input: &mut Parser<'_>) -> Parse<Self> {
        Self::parse_value(input, false)
    }

    fn parse_value(input: &mut Parser<'_>, allows_braces: bool) -> Parse<Self> {
        input.skip_whitespace();
        let start = input.position();
        let mut references = Vec::new();
        scan(input, start.byte_index(), &mut references, allows_braces)?;
        Ok(Self {
            text: input.slice_from(start).trim_end().into(),
            references: references.into(),
        })
    }

    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn has_references(&self) -> bool {
        !self.references.is_empty()
    }

    pub(crate) fn each_reference<'a>(&'a self, visit: &mut dyn FnMut(&'a Arc<str>)) {
        fn walk<'a>(references: &'a [Reference], visit: &mut dyn FnMut(&'a Arc<str>)) {
            for reference in references {
                visit(&reference.name);
                if let Some(fallback) = &reference.fallback {
                    walk(&fallback.references, visit);
                }
            }
        }
        walk(&self.references, visit);
    }
}

fn scan(
    input: &mut Parser<'_>,
    base: usize,
    references: &mut Vec<Reference>,
    allows_braces: bool,
) -> Parse<()> {
    loop {
        let start = input.position().byte_index() - base;
        let token = match input.next_including_whitespace() {
            Ok(token) => token,
            Err(error) if error.kind == BasicParseErrorKind::EndOfInput => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        match token {
            Token::Function(name) if name.eq_ignore_ascii_case("var") => {
                let (name, fallback) =
                    input.parse_nested_block(|input| parse_reference(input, base))?;
                references.push(Reference {
                    range: start..input.position().byte_index() - base,
                    name,
                    fallback,
                });
            }
            Token::CurlyBracketBlock if !allows_braces => {
                return Err(ParseError::unexpected_token());
            }
            Token::Function(_)
            | Token::ParenthesisBlock
            | Token::SquareBracketBlock
            | Token::CurlyBracketBlock => {
                input.parse_nested_block(|input| scan(input, base, references, true))?;
            }
            token if token.is_parse_error() => return Err(ParseError::unexpected_token()),
            _ => {}
        }
    }
}

fn parse_reference(input: &mut Parser<'_>, base: usize) -> Parse<(Arc<str>, Option<Fallback>)> {
    let name = input.expect_ident_cloned()?;
    if !name.starts_with("--") || name.len() == 2 {
        return Err(ParseError::unexpected_token());
    }
    let name = Arc::from(name.as_ref());
    if input.is_exhausted() {
        return Ok((name, None));
    }
    input.expect_comma()?;
    let start = input.position().byte_index() - base;
    let mut references = Vec::new();
    scan(input, base, &mut references, true)?;
    let range = start..input.position().byte_index() - base;
    Ok((name, Some(Fallback { range, references })))
}

/// Substitutes `var()` while bounding how much text the variables of one element can produce.
/// Without a bound, thirty short declarations that double each other produce gigabytes.
pub(crate) struct Expansion {
    remaining: usize,
}

impl Default for Expansion {
    fn default() -> Self {
        Self {
            remaining: 4 * 1024 * 1024,
        }
    }
}

pub(crate) enum ExpansionError {
    Undefined(Arc<str>),
    TooLarge,
}

impl ExpansionError {
    pub(crate) fn into_issue(self, property: &str) -> Issue {
        let property = property.into();
        match self {
            Self::Undefined(variable) => Issue::UndefinedVariable {
                property,
                variable: variable.as_ref().into(),
            },
            Self::TooLarge => Issue::ExpansionTooLarge(property),
        }
    }
}

impl Expansion {
    pub(crate) fn expand(
        &mut self,
        template: &Template,
        variables: &CustomProperties,
    ) -> Result<Arc<str>, ExpansionError> {
        if !template.has_references() {
            return Ok(template.text.clone());
        }
        let mut output = String::with_capacity(template.text.len());
        let whole = 0..template.text.len();
        self.append(
            &template.text,
            whole,
            &template.references,
            variables,
            &mut output,
        )?;
        Ok(output.trim().into())
    }

    fn append(
        &mut self,
        text: &str,
        range: Range<usize>,
        references: &[Reference],
        variables: &CustomProperties,
        output: &mut String,
    ) -> Result<(), ExpansionError> {
        let mut position = range.start;
        for reference in references {
            self.push(&text[position..reference.range.start], output)?;
            position = reference.range.end;
            match (variables.get(&reference.name), &reference.fallback) {
                (Some(property), _) => self.push(&property.value, output)?,
                (None, Some(fallback)) => self.append(
                    text,
                    fallback.range.clone(),
                    &fallback.references,
                    variables,
                    output,
                )?,
                (None, None) => return Err(ExpansionError::Undefined(reference.name.clone())),
            }
        }
        self.push(&text[position..range.end], output)
    }

    fn push(&mut self, piece: &str, output: &mut String) -> Result<(), ExpansionError> {
        self.remaining = self
            .remaining
            .checked_sub(piece.len())
            .ok_or(ExpansionError::TooLarge)?;
        if let (Some(last), Some(first)) = (output.chars().next_back(), piece.chars().next())
            && could_join(last, first)
        {
            output.push_str("/**/");
        }
        output.push_str(piece);
        Ok(())
    }
}

/// Whether two adjacent characters might tokenize as one token. Substitution works on tokens, so
/// `var(--n)px` must not become a dimension.
fn could_join(last: char, first: char) -> bool {
    let separates = |character: char| {
        character.is_ascii_whitespace() || matches!(character, ',' | ':' | ';' | '[' | ']' | '{')
    };
    !(separates(last)
        || matches!(last, '(' | ')' | '}' | '"' | '\'')
        || separates(first)
        || matches!(first, ')' | '}' | '"' | '\''))
}
