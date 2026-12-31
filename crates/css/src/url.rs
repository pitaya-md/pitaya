use std::fmt;
use std::sync::Arc;

use cssparser::{Parser, Token};

use crate::diagnostic::Parse;
use crate::parse::{Context, ParseValue, parser};

/// The address of a file, as in `url("icons/done.svg")`. Nothing here opens it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Url(Arc<str>);

impl Url {
    pub fn new(address: impl Into<Arc<str>>) -> Self {
        Self(address.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Url {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("url(")?;
        cssparser::serialize_string(&self.0, formatter)?;
        formatter.write_str(")")
    }
}

/// `None` stands for `none`.
impl ParseValue for Option<Url> {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        if input
            .try_parse(|input| input.expect_ident_matching("none"))
            .is_ok()
        {
            return Ok(None);
        }
        let address = input.expect_url()?;
        Ok(Some(Url(address.as_ref().into())))
    }
}

/// Every address in the text of a value, also inside of functions.
pub(crate) fn urls_in(text: &str) -> Vec<Url> {
    let mut urls = Vec::new();
    scan(&mut parser(text), &mut urls);
    urls
}

fn scan(input: &mut Parser<'_>, urls: &mut Vec<Url>) {
    loop {
        if let Ok(address) = input.try_parse(|input| input.expect_url()) {
            urls.push(Url(address.as_ref().into()));
            continue;
        }
        let nests = match input.next() {
            Err(_) => return,
            Ok(token) => matches!(
                token,
                Token::Function(_)
                    | Token::ParenthesisBlock
                    | Token::SquareBracketBlock
                    | Token::CurlyBracketBlock
            ),
        };
        if nests {
            // What is too deep to read holds no address either.
            let nested = input.parse_nested_block(|input| -> Parse<()> {
                scan(input, urls);
                Ok(())
            });
            nested.unwrap_or_default();
        }
    }
}
