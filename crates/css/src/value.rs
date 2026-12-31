use std::fmt;

use cssparser::{Parser, match_ignore_ascii_case};

use crate::diagnostic::Parse;
use crate::parse::{Context, ParseValue, unsupported};
use crate::{
    BackgroundSize, Color, ColorScheme, Content, FontFamilies, FontWeight, Gradient, GridAreas,
    GridFlow, GridLine, Keyword, Length, LineHeight, Shadows, TrackList, Transform, Url,
};

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Value {
    Color(Color),
    /// The element's own `color`, wherever this value is inherited to.
    CurrentColor,
    Gradient(Gradient),
    /// A picture, or a shape that the box is cut to.
    Url(Url),
    BackgroundSize(BackgroundSize),
    Length(Length),
    Number(f32),
    Keyword(Keyword),
    Shadows(Shadows),
    FontFamilies(FontFamilies),
    FontWeight(FontWeight),
    LineHeight(LineHeight),
    ColorSchemes(ColorSchemes),
    Content(Content),
    GridAreas(GridAreas),
    GridFlow(GridFlow),
    GridLine(GridLine),
    /// The gaps between the cells of a table, in pixels.
    Spacing {
        horizontal: f32,
        vertical: f32,
    },
    TrackList(TrackList),
    Transform(Transform),
    /// The property was reset, as `border: 0` does to the border style.
    Initial,
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Color(color) => color.fmt(formatter),
            Self::CurrentColor => formatter.write_str("currentcolor"),
            Self::Gradient(gradient) => gradient.fmt(formatter),
            Self::Url(url) => url.fmt(formatter),
            Self::BackgroundSize(size) => size.fmt(formatter),
            Self::Length(length) => length.fmt(formatter),
            Self::Number(number) => number.fmt(formatter),
            Self::Keyword(keyword) => keyword.fmt(formatter),
            Self::Shadows(shadows) => shadows.fmt(formatter),
            Self::FontFamilies(families) => families.fmt(formatter),
            Self::FontWeight(weight) => weight.fmt(formatter),
            Self::LineHeight(line_height) => line_height.fmt(formatter),
            Self::ColorSchemes(schemes) => schemes.fmt(formatter),
            Self::Content(content) => content.fmt(formatter),
            Self::GridAreas(areas) => areas.fmt(formatter),
            Self::GridFlow(flow) => flow.fmt(formatter),
            Self::GridLine(line) => line.fmt(formatter),
            Self::Spacing {
                horizontal,
                vertical,
            } => write!(formatter, "{horizontal}px {vertical}px"),
            Self::TrackList(tracks) => tracks.fmt(formatter),
            Self::Transform(transform) => transform.fmt(formatter),
            Self::Initial => formatter.write_str("initial"),
        }
    }
}

/// The schemes an element can be drawn in. Neither set means `normal`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ColorSchemes {
    pub light: bool,
    pub dark: bool,
}

impl ColorSchemes {
    pub fn used(self, preferred: ColorScheme) -> ColorScheme {
        match (self.light, self.dark) {
            (true, true) => preferred,
            (false, true) => ColorScheme::Dark,
            (_, false) => ColorScheme::Light,
        }
    }
}

impl ParseValue for ColorSchemes {
    fn parse(input: &mut Parser<'_>, _: &Context) -> Parse<Self> {
        if input
            .try_parse(|input| input.expect_ident_matching("normal"))
            .is_ok()
        {
            return Ok(Self::default());
        }
        let mut schemes = Self::default();
        let mut only = false;
        while !input.is_exhausted() {
            let name = input.expect_ident_cloned()?;
            match_ignore_ascii_case! { &name,
                "light" => schemes.light = true,
                "dark" => schemes.dark = true,
                "only" if !only => only = true,
                _ => return unsupported(),
            }
        }
        if schemes == Self::default() {
            return unsupported();
        }
        Ok(schemes)
    }
}

impl fmt::Display for ColorSchemes {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match (self.light, self.dark) {
            (false, false) => "normal",
            (true, false) => "light",
            (false, true) => "dark",
            (true, true) => "light dark",
        })
    }
}
