use std::fmt;

use cssparser::Parser;

use crate::calc::{self, Quantity};
use crate::diagnostic::Parse;
use crate::parse::{Context, ParseValue, unsupported};

/// A resolved length: `px` pixels plus `percent` percent of a size that only layout knows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Length {
    pub px: f32,
    pub percent: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RelativeLength {
    pub em: f32,
    pub fixed: Length,
}

impl Length {
    pub const ZERO: Self = Self::px(0.0);

    pub const fn px(px: f32) -> Self {
        Self { px, percent: 0.0 }
    }

    pub const fn percent(percent: f32) -> Self {
        Self { px: 0.0, percent }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    pub top: RelativeLength,
    pub right: RelativeLength,
    pub bottom: RelativeLength,
    pub left: RelativeLength,
}

impl Insets {
    pub const fn symmetric(vertical: RelativeLength, horizontal: RelativeLength) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }
}

impl RelativeLength {
    pub const fn px(px: f32) -> Self {
        Self {
            em: 0.0,
            fixed: Length::px(px),
        }
    }

    pub const fn em(em: f32) -> Self {
        Self {
            em,
            fixed: Length::ZERO,
        }
    }

    pub fn resolve(self, font_size: f32) -> Length {
        Length {
            px: self.fixed.px + self.em * font_size,
            percent: self.fixed.percent,
        }
    }
}

impl From<Length> for RelativeLength {
    fn from(fixed: Length) -> Self {
        Self { em: 0.0, fixed }
    }
}

impl fmt::Display for Length {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        RelativeLength::from(*self).fmt(formatter)
    }
}

impl fmt::Display for RelativeLength {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let terms = [
            (self.fixed.px, "px"),
            (self.em, "em"),
            (self.fixed.percent, "%"),
        ];
        let mut used = terms.into_iter().filter(|(value, _)| *value != 0.0);
        let Some((value, unit)) = used.next() else {
            return formatter.write_str("0px");
        };
        let rest: Vec<_> = used.collect();
        if rest.is_empty() {
            return write!(formatter, "{value}{unit}");
        }
        write!(formatter, "calc({value}{unit}")?;
        for (value, unit) in rest {
            let sign = if value < 0.0 { '-' } else { '+' };
            write!(formatter, " {sign} {}{unit}", value.abs())?;
        }
        formatter.write_str(")")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sign {
    Any,
    NonNegative,
}

pub(crate) fn parse_relative_length(
    input: &mut Parser<'_>,
    context: &Context,
    sign: Sign,
) -> Parse<RelativeLength> {
    let start = input.position();
    let quantity = calc::parse_quantity(input, context)?;
    let is_literal = !input.slice_from(start).trim_end().ends_with(')');
    let length = match quantity {
        Quantity::Length(length) => length,
        Quantity::Number(0.0) if is_literal => RelativeLength::default(),
        Quantity::Number(_) => return unsupported(),
    };
    let terms = [length.em, length.fixed.px, length.fixed.percent];
    if !terms.iter().all(|term| term.is_finite()) {
        return unsupported();
    }
    let is_negative = terms.iter().any(|term| *term < 0.0) && terms.iter().all(|term| *term <= 0.0);
    match sign {
        Sign::NonNegative if is_negative && is_literal => unsupported(),
        Sign::NonNegative if is_negative => Ok(RelativeLength::default()),
        _ => Ok(length),
    }
}

pub(crate) fn parse_length(input: &mut Parser<'_>, context: &Context, sign: Sign) -> Parse<Length> {
    let length = parse_relative_length(input, context, sign)?;
    if length.em != 0.0 {
        return unsupported();
    }
    Ok(length.fixed)
}

pub(crate) fn parse_px(input: &mut Parser<'_>, context: &Context, sign: Sign) -> Parse<f32> {
    let length = parse_length(input, context, sign)?;
    if length.percent != 0.0 {
        return unsupported();
    }
    Ok(length.px)
}

impl ParseValue for RelativeLength {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        parse_relative_length(input, context, Sign::Any)
    }
}

impl ParseValue for Insets {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let top = parse_relative_length(input, context, Sign::NonNegative)?;
        let mut next = |missing| {
            if input.is_exhausted() {
                return Ok(missing);
            }
            parse_relative_length(input, context, Sign::NonNegative)
        };
        let right = next(top)?;
        let bottom = next(top)?;
        let left = next(right)?;
        Ok(Self {
            top,
            right,
            bottom,
            left,
        })
    }
}

impl fmt::Display for Insets {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            top,
            right,
            bottom,
            left,
        } = self;
        if left != right {
            write!(formatter, "{top} {right} {bottom} {left}")
        } else if top != bottom {
            write!(formatter, "{top} {right} {bottom}")
        } else if top != right {
            write!(formatter, "{top} {right}")
        } else {
            top.fmt(formatter)
        }
    }
}
