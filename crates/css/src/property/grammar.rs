use cssparser::Parser;

use super::Longhand;
use crate::calc::{parse_number, parse_percentage};
use crate::diagnostic::Parse;
use crate::font::parse_font_size;
use crate::length::{Sign, parse_length, parse_px};
use crate::parse::{Context, ParseValue, unsupported};
use crate::{
    BackgroundSize, Color, ColorSchemes, Content, FontFamilies, FontWeight, Gradient, GridAreas,
    GridFlow, GridLine, Keyword, Length, LineHeight, Shadows, TrackList, Transform, Url, Value,
};

#[derive(Clone, Copy)]
pub(super) enum Grammar {
    BackgroundSize,
    Color,
    ColorSchemes,
    Content,
    FontFamilies,
    FontSize,
    FontWeight,
    GridAreas,
    GridFlow,
    GridLine,
    Image,
    Integer(&'static [Keyword]),
    Keyword(&'static [Keyword]),
    Length(LengthGrammar),
    LineHeight,
    LineWidth,
    NonNegativeNumber,
    Opacity,
    /// A colour or `none`, as SVG shapes are filled with.
    Paint,
    Ratio,
    Shadows,
    Spacing,
    StrokeWidth,
    TrackList,
    Tracks,
    Transform,
}

#[derive(Clone, Copy)]
pub(super) struct LengthGrammar {
    sign: Sign,
    allows_percent: bool,
    keywords: &'static [Keyword],
}

impl LengthGrammar {
    pub(super) const ANY: Self = Self {
        sign: Sign::Any,
        allows_percent: true,
        keywords: &[],
    };
    pub(super) const NON_NEGATIVE: Self = Self {
        sign: Sign::NonNegative,
        ..Self::ANY
    };

    pub(super) const fn or(self, keywords: &'static [Keyword]) -> Self {
        Self { keywords, ..self }
    }

    pub(super) const fn without_percent(self) -> Self {
        Self {
            allows_percent: false,
            ..self
        }
    }
}

impl Longhand {
    pub(super) fn parse(self, input: &mut Parser<'_>, context: &Context) -> Parse<Value> {
        match self.grammar() {
            Grammar::BackgroundSize => {
                BackgroundSize::parse(input, context).map(Value::BackgroundSize)
            }
            Grammar::Color => parse_color(input, context),
            Grammar::ColorSchemes => ColorSchemes::parse(input, context).map(Value::ColorSchemes),
            Grammar::FontFamilies => FontFamilies::parse(input, context).map(Value::FontFamilies),
            Grammar::FontSize => {
                parse_font_size(input, context).map(|size| Value::Length(Length::px(size)))
            }
            Grammar::FontWeight => FontWeight::parse(input, context).map(Value::FontWeight),
            Grammar::Image => match input.try_parse(|input| Option::<Url>::parse(input, context)) {
                Ok(url) => Ok(url.map_or(Value::Keyword(Keyword::None), Value::Url)),
                Err(_) => Gradient::parse(input, context).map(Value::Gradient),
            },
            Grammar::Integer(keywords) => {
                parse_keyword(input, keywords).or_else(|_| parse_integer(input))
            }
            Grammar::Keyword(keywords) => parse_keyword(input, keywords),
            Grammar::Length(grammar) => parse_keyword(input, grammar.keywords).or_else(|_| {
                let length = parse_length(input, context, grammar.sign)?;
                if length.percent != 0.0 && !grammar.allows_percent {
                    return unsupported();
                }
                Ok(Value::Length(length))
            }),
            Grammar::LineHeight => LineHeight::parse(input, context).map(Value::LineHeight),
            Grammar::LineWidth => parse_line_width(input, context),
            Grammar::NonNegativeNumber => match parse_number(input, context)? {
                number if number >= 0.0 => Ok(Value::Number(number)),
                _ => unsupported(),
            },
            Grammar::Opacity => {
                let opacity = input
                    .try_parse(|input| parse_number(input, context))
                    .or_else(|_| parse_percentage(input, context).map(|share| share / 100.0))?;
                Ok(Value::Number(opacity.clamp(0.0, 1.0)))
            }
            Grammar::Shadows => Shadows::parse(input, context).map(Value::Shadows),
            Grammar::Content => Content::parse(input, context).map(Value::Content),
            Grammar::GridAreas => parse_keyword(input, &[Keyword::None])
                .or_else(|_| GridAreas::parse(input, context).map(Value::GridAreas)),
            Grammar::GridFlow => GridFlow::parse(input, context).map(Value::GridFlow),
            Grammar::GridLine => GridLine::parse(input, context).map(Value::GridLine),
            Grammar::Paint => {
                parse_keyword(input, &[Keyword::None]).or_else(|_| parse_color(input, context))
            }
            Grammar::Ratio => parse_ratio(input, context),
            Grammar::Spacing => {
                let horizontal = parse_px(input, context, Sign::NonNegative)?;
                let vertical = input
                    .try_parse(|input| parse_px(input, context, Sign::NonNegative))
                    .unwrap_or(horizontal);
                Ok(Value::Spacing {
                    horizontal,
                    vertical,
                })
            }
            Grammar::StrokeWidth => input
                .try_parse(|input| parse_number(input, context))
                .or_else(|_| parse_px(input, context, Sign::NonNegative))
                .map(|width| Value::Length(Length::px(width))),
            Grammar::TrackList => parse_keyword(input, &[Keyword::None])
                .or_else(|_| TrackList::parse(input, context).map(Value::TrackList)),
            Grammar::Tracks => TrackList::parse_tracks(input, context).map(Value::TrackList),
            Grammar::Transform => parse_keyword(input, &[Keyword::None])
                .or_else(|_| Transform::parse(input, context).map(Value::Transform)),
        }
    }
}

fn parse_color(input: &mut Parser<'_>, context: &Context) -> Parse<Value> {
    if input
        .try_parse(|input| input.expect_ident_matching("currentcolor"))
        .is_ok()
    {
        return Ok(Value::CurrentColor);
    }
    Color::parse(input, context).map(Value::Color)
}

fn parse_keyword(input: &mut Parser<'_>, keywords: &[Keyword]) -> Parse<Value> {
    input.try_parse(|input| {
        let name = input.expect_ident()?;
        keywords
            .iter()
            .find(|keyword| name.eq_ignore_ascii_case(keyword.name()))
            .map_or_else(unsupported, |keyword| Ok(Value::Keyword(*keyword)))
    })
}

/// `auto` before a ratio only matters for images, which use their own size when they have one.
fn parse_ratio(input: &mut Parser<'_>, context: &Context) -> Parse<Value> {
    let is_auto = parse_keyword(input, &[Keyword::Auto]).is_ok();
    if is_auto && input.is_exhausted() {
        return Ok(Value::Keyword(Keyword::Auto));
    }
    let width = parse_number(input, context)?;
    let height = match input.try_parse(|input| input.expect_delim('/')) {
        Ok(()) => parse_number(input, context)?,
        Err(_) => 1.0,
    };
    if width <= 0.0 || height <= 0.0 {
        return Ok(Value::Keyword(Keyword::Auto));
    }
    Ok(Value::Number(width / height))
}

fn parse_integer(input: &mut Parser<'_>) -> Parse<Value> {
    Ok(Value::Number(input.expect_integer()? as f32))
}

fn parse_line_width(input: &mut Parser<'_>, context: &Context) -> Parse<Value> {
    let keywords = [("thin", 1.0), ("medium", 3.0), ("thick", 5.0)];
    let keyword = input.try_parse(|input| -> Parse<f32> {
        let name = input.expect_ident()?;
        keywords
            .iter()
            .find(|(keyword, _)| name.eq_ignore_ascii_case(keyword))
            .map_or_else(unsupported, |(_, width)| Ok(*width))
    });
    let width = keyword.or_else(|_| parse_px(input, context, Sign::NonNegative))?;
    Ok(Value::Length(Length::px(width)))
}
