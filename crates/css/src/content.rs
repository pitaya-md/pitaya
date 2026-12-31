use std::fmt;
use std::sync::Arc;

use cssparser::{Parser, Token};

use crate::diagnostic::Parse;
use crate::parse::{Context, ParseValue, unsupported};

/// What `::before` and `::after` insert.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    None,
    Normal,
    Items(Arc<[ContentItem]>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContentItem {
    Text(Arc<str>),
    /// The value of an attribute of the element around the content.
    Attribute(Arc<str>),
}

impl ParseValue for Content {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        for (name, content) in [("none", Self::None), ("normal", Self::Normal)] {
            if input
                .try_parse(|input| input.expect_ident_matching(name))
                .is_ok()
            {
                return Ok(content);
            }
        }
        let mut items = Vec::new();
        while !input.is_exhausted() {
            let item = match input.next()?.clone() {
                Token::QuotedString(text) => ContentItem::Text(text.as_ref().into()),
                Token::Function(name) if name.eq_ignore_ascii_case("attr") => {
                    let name = input.parse_nested_block(|input| -> Parse<_> {
                        Ok(input.expect_ident()?.to_ascii_lowercase())
                    })?;
                    ContentItem::Attribute(name.into())
                }
                _ => return unsupported(),
            };
            items.push(item);
        }
        if items.is_empty() {
            return unsupported();
        }
        Ok(Self::Items(items.into()))
    }
}

impl fmt::Display for Content {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let items = match self {
            Self::None => return formatter.write_str("none"),
            Self::Normal => return formatter.write_str("normal"),
            Self::Items(items) => items,
        };
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                formatter.write_str(" ")?;
            }
            match item {
                ContentItem::Text(text) => cssparser::serialize_string(text, formatter)?,
                ContentItem::Attribute(name) => write!(formatter, "attr({name})")?,
            }
        }
        Ok(())
    }
}
