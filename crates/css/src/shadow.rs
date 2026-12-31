use std::fmt;
use std::sync::Arc;

use cssparser::Parser;

use crate::Color;
use crate::diagnostic::Parse;
use crate::length::{Sign, parse_px};
use crate::parse::{Context, ParseValue, unsupported};

#[derive(Clone, Debug, PartialEq)]
pub struct Shadows(Arc<[Shadow]>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub inset: bool,
}

impl Shadows {
    pub fn new(shadows: impl IntoIterator<Item = Shadow>) -> Self {
        Self(shadows.into_iter().collect())
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Shadow> {
        self.0.iter()
    }
}

impl<'a> IntoIterator for &'a Shadows {
    type Item = &'a Shadow;
    type IntoIter = std::slice::Iter<'a, Shadow>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl ParseValue for Shadows {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        if input
            .try_parse(|input| input.expect_ident_matching("none"))
            .is_ok()
        {
            return Ok(Self(Arc::default()));
        }
        let shadows = input.parse_comma_separated(|input| Shadow::parse(input, context))?;
        Ok(Self(shadows.into()))
    }
}

impl ParseValue for Shadow {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let mut color = None;
        let mut lengths = None;
        let mut inset = false;
        while !input.is_exhausted() {
            if !inset
                && input
                    .try_parse(|input| input.expect_ident_matching("inset"))
                    .is_ok()
            {
                inset = true;
            } else if lengths.is_none()
                && let Ok(offset_x) = input.try_parse(|input| parse_px(input, context, Sign::Any))
            {
                let offset_y = parse_px(input, context, Sign::Any)?;
                let blur = input
                    .try_parse(|input| parse_px(input, context, Sign::NonNegative))
                    .ok();
                let spread = blur.and_then(|_| {
                    input
                        .try_parse(|input| parse_px(input, context, Sign::Any))
                        .ok()
                });
                lengths = Some((
                    offset_x,
                    offset_y,
                    blur.unwrap_or(0.0),
                    spread.unwrap_or(0.0),
                ));
            } else if color.is_none() {
                color = Some(Color::parse(input, context)?);
            } else {
                return unsupported();
            }
        }
        let color = color.or_else(|| {
            context.mark_contextual();
            context.current_color
        });
        let (Some(color), Some((offset_x, offset_y, blur, spread))) = (color, lengths) else {
            return unsupported();
        };
        Ok(Self {
            color,
            offset_x,
            offset_y,
            blur,
            spread,
            inset,
        })
    }
}

impl fmt::Display for Shadows {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return formatter.write_str("none");
        }
        for (index, shadow) in self.iter().enumerate() {
            if index > 0 {
                formatter.write_str(", ")?;
            }
            shadow.fmt(formatter)?;
        }
        Ok(())
    }
}

impl fmt::Display for Shadow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.inset {
            formatter.write_str("inset ")?;
        }
        write!(
            formatter,
            "{}px {}px {}px {}px {}",
            self.offset_x, self.offset_y, self.blur, self.spread, self.color
        )
    }
}
