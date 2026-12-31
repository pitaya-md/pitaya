use std::{ops::RangeInclusive, sync::Arc};

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, match_ignore_ascii_case,
};

use crate::diagnostic::Parse;
use crate::font::{FontFamily, parse_family};
use crate::{Issue, Location};

/// A font that a sheet brings, from an `@font-face` rule.
#[derive(Clone, Debug, PartialEq)]
pub struct FontFace {
    pub family: Arc<str>,
    /// From the one to try first.
    pub sources: Vec<FontSource>,
    /// A single weight, except in a font that holds all from one to another.
    pub weight: RangeInclusive<f32>,
    pub is_italic: bool,
    pub location: Location,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FontSource {
    Url(Box<str>),
    /// The name of a font that the computer may have.
    Local(Arc<str>),
}

/// `None` when the rule lacks a family or a source, without which it does nothing.
pub(super) fn parse_font_face(input: &mut Parser<'_>, location: Location) -> Option<FontFace> {
    let mut found = Descriptors::default();
    // A descriptor that cannot be read counts as not being there, as in browsers.
    RuleBodyParser::new(input, &mut found).for_each(drop);
    Some(FontFace {
        family: found.family?,
        sources: found.sources.filter(|sources| !sources.is_empty())?,
        weight: found.weight.unwrap_or(400.0..=400.0),
        is_italic: found.is_italic,
        location,
    })
}

#[derive(Default)]
struct Descriptors {
    family: Option<Arc<str>>,
    sources: Option<Vec<FontSource>>,
    weight: Option<RangeInclusive<f32>>,
    is_italic: bool,
}

impl<'i> DeclarationParser<'i> for Descriptors {
    type Declaration = ();
    type Error = Issue;

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _: &ParserState,
    ) -> Parse<()> {
        match_ignore_ascii_case! { &name,
            "font-family" => {
                let FontFamily::Named(family) = parse_family(input)? else {
                    return Err(ParseError::unexpected_token());
                };
                self.family = Some(family);
            },
            "src" => {
                let sources = input.parse_comma_separated(|input| {
                    let source = input.try_parse(parse_source).ok();
                    while input.next().is_ok() {}
                    Ok(source)
                })?;
                self.sources = Some(sources.into_iter().flatten().collect());
            },
            "font-weight" => {
                let first = parse_weight(input)?;
                let last = input.try_parse(parse_weight).unwrap_or(first);
                self.weight = Some(first.min(last)..=first.max(last));
            },
            "font-style" => {
                let style = input.expect_ident()?;
                self.is_italic = !style.eq_ignore_ascii_case("normal");
                while input.next().is_ok() {}
            },
            _ => while input.next().is_ok() {},
        }
        Ok(())
    }
}

fn parse_source(input: &mut Parser<'_>) -> Parse<FontSource> {
    if let Ok(address) = input.try_parse(|input| input.expect_url()) {
        return Ok(FontSource::Url(address.as_ref().into()));
    }
    input.expect_function_matching("local")?;
    input.parse_nested_block(|input| match parse_family(input)? {
        FontFamily::Named(name) => Ok(FontSource::Local(name)),
        FontFamily::Generic(_) => Err(ParseError::unexpected_token()),
    })
}

fn parse_weight(input: &mut Parser<'_>) -> Parse<f32> {
    if let Ok(weight) = input.try_parse(|input| input.expect_number()) {
        return match (1.0..=1000.0).contains(&weight) {
            true => Ok(weight),
            false => Err(ParseError::unexpected_token()),
        };
    }
    match_ignore_ascii_case! { &input.expect_ident_cloned()?,
        "normal" => Ok(400.0),
        "bold" => Ok(700.0),
        _ => Err(ParseError::unexpected_token()),
    }
}

impl AtRuleParser<'_> for Descriptors {
    type Prelude = ();
    type AtRule = ();
    type Error = Issue;
}

impl QualifiedRuleParser<'_> for Descriptors {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = Issue;
}

impl RuleBodyItemParser<'_, (), Issue> for Descriptors {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}
