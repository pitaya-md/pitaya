use cssparser::{CowRcStr, ParseError, ParseErrorKind, Parser, Token, match_ignore_ascii_case};

use crate::diagnostic::{Parse, excerpt};
use crate::length::{Sign, parse_px};
use crate::parse::{Context, unsupported};
use crate::{ColorScheme, Environment, Issue};

#[derive(Debug)]
pub(crate) struct MediaQueryList(Vec<MediaQuery>);

#[derive(Debug)]
struct MediaQuery {
    is_negated: bool,
    matches_type: bool,
    condition: Option<Condition>,
}

#[derive(Debug)]
enum Condition {
    Feature(Feature),
    Not(Box<Condition>),
    All(Vec<Condition>),
    Any(Vec<Condition>),
    /// Neither true nor false, as Media Queries defines for what it does not know.
    Unknown,
}

#[derive(Debug)]
enum Feature {
    Width(Vec<Bound>),
    Height(Vec<Bound>),
    PrefersColorScheme(ColorScheme),
    /// Something that every computer answers the same way.
    Fixed(bool),
}

#[derive(Clone, Copy, Debug)]
struct Bound {
    comparison: Comparison,
    px: f32,
}

#[derive(Clone, Copy, Debug)]
enum Comparison {
    Less,
    LessOrEqual,
    Equal,
    GreaterOrEqual,
    Greater,
}

impl MediaQueryList {
    pub(crate) fn parse(
        input: &mut Parser<'_>,
        unsupported_conditions: &mut Vec<Issue>,
    ) -> Parse<Self> {
        if input.is_exhausted() {
            return Ok(Self(vec![MediaQuery {
                is_negated: false,
                matches_type: true,
                condition: None,
            }]));
        }
        input
            .parse_comma_separated(|input| parse_query(input, unsupported_conditions))
            .map(Self)
    }

    pub(crate) fn matches(&self, environment: &Environment) -> bool {
        self.0.iter().any(|query| {
            let condition = match &query.condition {
                Some(condition) => condition.evaluate(environment),
                None => Some(true),
            };
            let is_match = if query.matches_type {
                condition
            } else {
                Some(false)
            };
            is_match.is_some_and(|is_match| is_match != query.is_negated)
        })
    }
}

impl Condition {
    fn evaluate(&self, environment: &Environment) -> Option<bool> {
        match self {
            Self::Unknown => None,
            Self::Not(condition) => condition.evaluate(environment).map(|value| !value),
            Self::All(conditions) => combine(conditions, environment, false),
            Self::Any(conditions) => combine(conditions, environment, true),
            Self::Feature(Feature::Width(bounds)) => {
                Some(within(bounds, environment.viewport_width))
            }
            Self::Feature(Feature::Height(bounds)) => {
                Some(within(bounds, environment.viewport_height))
            }
            Self::Feature(Feature::Fixed(is_met)) => Some(*is_met),
            Self::Feature(Feature::PrefersColorScheme(scheme)) => {
                Some(*scheme == environment.color_scheme)
            }
        }
    }
}

fn combine(conditions: &[Condition], environment: &Environment, decisive: bool) -> Option<bool> {
    let mut result = Some(!decisive);
    for condition in conditions {
        match condition.evaluate(environment) {
            Some(value) if value == decisive => return Some(decisive),
            Some(_) => {}
            None => result = None,
        }
    }
    result
}

fn within(bounds: &[Bound], actual: f32) -> bool {
    bounds.iter().all(|bound| match bound.comparison {
        Comparison::Less => actual < bound.px,
        Comparison::LessOrEqual => actual <= bound.px,
        Comparison::Equal => actual == bound.px,
        Comparison::GreaterOrEqual => actual >= bound.px,
        Comparison::Greater => actual > bound.px,
    })
}

fn parse_query(input: &mut Parser<'_>, issues: &mut Vec<Issue>) -> Parse<MediaQuery> {
    let typed = input.try_parse(|input| -> Parse<(bool, bool)> {
        let mut name = input.expect_ident_cloned()?;
        let is_negated = name.eq_ignore_ascii_case("not");
        if is_negated || name.eq_ignore_ascii_case("only") {
            name = input.expect_ident_cloned()?;
        }
        let matches_type = match_ignore_ascii_case! { &name,
            "all" | "screen" => true,
            "and" | "or" | "not" | "only" | "layer" => return unsupported(),
            _ => false,
        };
        Ok((is_negated, matches_type))
    });
    let Ok((is_negated, matches_type)) = typed else {
        return Ok(MediaQuery {
            is_negated: false,
            matches_type: true,
            condition: Some(parse_condition(input, issues)?),
        });
    };
    let has_condition = input
        .try_parse(|input| input.expect_ident_matching("and"))
        .is_ok();
    let condition = if has_condition {
        Some(parse_condition(input, issues)?)
    } else {
        None
    };
    Ok(MediaQuery {
        is_negated,
        matches_type,
        condition,
    })
}

fn parse_condition(input: &mut Parser<'_>, issues: &mut Vec<Issue>) -> Parse<Condition> {
    if input
        .try_parse(|input| input.expect_ident_matching("not"))
        .is_ok()
    {
        return Ok(Condition::Not(Box::new(parse_group(input, issues)?)));
    }
    let first = parse_group(input, issues)?;
    let Ok(joiner) = input.try_parse(|input| input.expect_ident_cloned()) else {
        return Ok(first);
    };
    let mut conditions = vec![first, parse_group(input, issues)?];
    while !input.is_exhausted() {
        input.expect_ident_matching(&joiner)?;
        conditions.push(parse_group(input, issues)?);
    }
    match_ignore_ascii_case! { &joiner,
        "and" => Ok(Condition::All(conditions)),
        "or" => Ok(Condition::Any(conditions)),
        _ => unsupported(),
    }
}

fn parse_group(input: &mut Parser<'_>, issues: &mut Vec<Issue>) -> Parse<Condition> {
    input.expect_parenthesis_block()?;
    input.parse_nested_block(|input| {
        let start = input.state();
        let is_condition = match input.next()? {
            Token::ParenthesisBlock => true,
            Token::Ident(name) => name.eq_ignore_ascii_case("not"),
            _ => false,
        };
        input.reset(&start);
        if is_condition {
            return parse_condition(input, issues);
        }
        let position = input.position();
        match input.parse_entirely(parse_feature) {
            Ok(feature) => Ok(Condition::Feature(feature)),
            Err(error) => {
                if let ParseErrorKind::Custom(issue) = error.kind {
                    return Err(ParseError::custom(issue));
                }
                while input.next().is_ok() {}
                let text = excerpt(input.slice_from(position));
                issues.push(Issue::UnsupportedMediaCondition(text));
                Ok(Condition::Unknown)
            }
        }
    })
}

fn parse_feature(input: &mut Parser<'_>) -> Parse<Feature> {
    let Ok(name) = input.try_parse(|input| input.expect_ident_cloned()) else {
        return parse_range(input);
    };
    if input.is_exhausted() {
        return match_ignore_ascii_case! { &name,
            "hover" | "any-hover" | "pointer" | "any-pointer" | "prefers-reduced-motion" => {
                Ok(Feature::Fixed(true))
            },
            _ => unsupported(),
        };
    }
    if input.try_parse(|input| input.expect_colon()).is_err() {
        let comparison = parse_comparison(input)?;
        let px = parse_media_length(input)?;
        return sized_feature(&name, vec![Bound { comparison, px }]);
    }
    if name.eq_ignore_ascii_case("prefers-color-scheme") {
        let scheme = input.expect_ident_cloned()?;
        return match_ignore_ascii_case! { &scheme,
            "light" => Ok(Feature::PrefersColorScheme(ColorScheme::Light)),
            "dark" => Ok(Feature::PrefersColorScheme(ColorScheme::Dark)),
            _ => unsupported(),
        };
    }
    if let Ok(is_met) = input.try_parse(|input| parse_fixed_feature(&name, input)) {
        return Ok(Feature::Fixed(is_met));
    }
    let px = parse_media_length(input)?;
    let bound = |comparison| vec![Bound { comparison, px }];
    match_ignore_ascii_case! { &name,
        "width" => Ok(Feature::Width(bound(Comparison::Equal))),
        "min-width" => Ok(Feature::Width(bound(Comparison::GreaterOrEqual))),
        "max-width" => Ok(Feature::Width(bound(Comparison::LessOrEqual))),
        "height" => Ok(Feature::Height(bound(Comparison::Equal))),
        "min-height" => Ok(Feature::Height(bound(Comparison::GreaterOrEqual))),
        "max-height" => Ok(Feature::Height(bound(Comparison::LessOrEqual))),
        _ => unsupported(),
    }
}

/// There is always a mouse or a trackpad, and nothing here is animated.
fn parse_fixed_feature(name: &str, input: &mut Parser<'_>) -> Parse<bool> {
    let expected: &[&str] = match_ignore_ascii_case! { name,
        "hover" | "any-hover" => &["hover", "none"],
        "pointer" | "any-pointer" => &["fine", "coarse", "none"],
        "prefers-reduced-motion" => &["reduce", "no-preference"],
        _ => return unsupported(),
    };
    let value = input.expect_ident()?;
    let index = expected
        .iter()
        .position(|expected| value.eq_ignore_ascii_case(expected));
    index.map_or_else(unsupported, |index| Ok(index == 0))
}

fn parse_range(input: &mut Parser<'_>) -> Parse<Feature> {
    let px = parse_media_length(input)?;
    let comparison = parse_comparison(input)?.flipped();
    let mut bounds = vec![Bound { comparison, px }];
    let name = input.expect_ident_cloned()?;
    if !input.is_exhausted() {
        bounds.push(Bound {
            comparison: parse_comparison(input)?,
            px: parse_media_length(input)?,
        });
    }
    sized_feature(&name, bounds)
}

fn sized_feature(name: &CowRcStr<'_>, bounds: Vec<Bound>) -> Parse<Feature> {
    match_ignore_ascii_case! { name,
        "width" => Ok(Feature::Width(bounds)),
        "height" => Ok(Feature::Height(bounds)),
        _ => unsupported(),
    }
}

fn parse_comparison(input: &mut Parser<'_>) -> Parse<Comparison> {
    let (strict, or_equal) = match input.next()? {
        Token::Delim('=') => return Ok(Comparison::Equal),
        Token::Delim('<') => (Comparison::Less, Comparison::LessOrEqual),
        Token::Delim('>') => (Comparison::Greater, Comparison::GreaterOrEqual),
        _ => return unsupported(),
    };
    let has_equal = input.try_parse(|input| match input.next_including_whitespace() {
        Ok(Token::Delim('=')) => Ok(()),
        _ => Err(()),
    });
    Ok(if has_equal.is_ok() { or_equal } else { strict })
}

impl Comparison {
    fn flipped(self) -> Self {
        match self {
            Self::Less => Self::Greater,
            Self::LessOrEqual => Self::GreaterOrEqual,
            Self::Equal => Self::Equal,
            Self::GreaterOrEqual => Self::LessOrEqual,
            Self::Greater => Self::Less,
        }
    }
}

/// Relative lengths in media queries use the initial font size, not the one of the root element.
fn parse_media_length(input: &mut Parser<'_>) -> Parse<f32> {
    let mut context = Context::validation();
    context.viewport = None;
    parse_px(input, &context, Sign::Any)
}
