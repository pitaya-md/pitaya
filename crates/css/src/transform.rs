use std::fmt;
use std::sync::Arc;

use cssparser::{Parser, Token, match_ignore_ascii_case};

use crate::Length;
use crate::calc::parse_number;
use crate::diagnostic::Parse;
use crate::length::{Sign, parse_length};
use crate::parse::{Context, ParseValue, unsupported};

/// Transforms in the plane, in the order they are written.
#[derive(Clone, Debug, PartialEq)]
pub struct Transform(Arc<[TransformFunction]>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TransformFunction {
    /// Percentages refer to the size of the box itself.
    Translate(Length, Length),
    Scale(f32, f32),
    /// Clockwise, in degrees.
    Rotate(f32),
}

impl Transform {
    pub fn functions(&self) -> &[TransformFunction] {
        &self.0
    }
}

impl ParseValue for Transform {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let mut functions = Vec::new();
        while !input.is_exhausted() {
            let name = input.expect_function()?.clone();
            let function =
                input.parse_nested_block(|input| parse_function(&name, input, context))?;
            functions.push(function);
        }
        if functions.is_empty() {
            return unsupported();
        }
        Ok(Self(functions.into()))
    }
}

fn parse_function(
    name: &str,
    input: &mut Parser<'_>,
    context: &Context,
) -> Parse<TransformFunction> {
    let length = |input: &mut Parser<'_>| parse_length(input, context, Sign::Any);
    let has_second = |input: &mut Parser<'_>| input.try_parse(Parser::expect_comma).is_ok();
    match_ignore_ascii_case! { name,
        "translate" => {
            let x = length(input)?;
            let y = if has_second(input) { length(input)? } else { Length::ZERO };
            Ok(TransformFunction::Translate(x, y))
        },
        "translate3d" => {
            let x = length(input)?;
            input.expect_comma()?;
            let y = length(input)?;
            input.expect_comma()?;
            length(input)?;
            Ok(TransformFunction::Translate(x, y))
        },
        "translatex" => Ok(TransformFunction::Translate(length(input)?, Length::ZERO)),
        "translatey" => Ok(TransformFunction::Translate(Length::ZERO, length(input)?)),
        "translatez" => {
            length(input)?;
            Ok(TransformFunction::Translate(Length::ZERO, Length::ZERO))
        },
        "scale" => {
            let x = parse_number(input, context)?;
            let y = if has_second(input) { parse_number(input, context)? } else { x };
            Ok(TransformFunction::Scale(x, y))
        },
        "scalex" => Ok(TransformFunction::Scale(parse_number(input, context)?, 1.0)),
        "scaley" => Ok(TransformFunction::Scale(1.0, parse_number(input, context)?)),
        "rotate" | "rotatez" => Ok(TransformFunction::Rotate(parse_angle(input)?)),
        _ => unsupported(),
    }
}

pub(crate) fn parse_angle(input: &mut Parser<'_>) -> Parse<f32> {
    match *input.next()? {
        Token::Number { value: 0.0, .. } => Ok(0.0),
        Token::Dimension {
            value, ref unit, ..
        } => match_ignore_ascii_case! { unit,
            "deg" => Ok(value),
            "turn" => Ok(value * 360.0),
            "rad" => Ok(value.to_degrees()),
            "grad" => Ok(value * 0.9),
            _ => unsupported(),
        },
        _ => unsupported(),
    }
}

impl fmt::Display for Transform {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, function) in self.0.iter().enumerate() {
            if index > 0 {
                formatter.write_str(" ")?;
            }
            match function {
                TransformFunction::Translate(x, y) => write!(formatter, "translate({x}, {y})")?,
                TransformFunction::Scale(x, y) => write!(formatter, "scale({x}, {y})")?,
                TransformFunction::Rotate(degrees) => write!(formatter, "rotate({degrees}deg)")?,
            }
        }
        Ok(())
    }
}
