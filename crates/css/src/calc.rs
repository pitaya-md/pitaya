use cssparser::{Parser, Token, match_ignore_ascii_case};

use crate::diagnostic::Parse;
use crate::length::{Length, RelativeLength};
use crate::parse::{Context, unsupported};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Quantity {
    Number(f32),
    Length(RelativeLength),
}

impl Quantity {
    fn terms(self) -> [f32; 4] {
        match self {
            Self::Number(number) => [number, 0.0, 0.0, 0.0],
            Self::Length(length) => [0.0, length.em, length.fixed.px, length.fixed.percent],
        }
    }

    fn add(self, other: Self, sign: f32) -> Option<Self> {
        match (self, other) {
            (Self::Number(left), Self::Number(right)) => Some(Self::Number(left + sign * right)),
            (Self::Length(left), Self::Length(right)) => Some(Self::Length(RelativeLength {
                em: left.em + sign * right.em,
                fixed: Length {
                    px: left.fixed.px + sign * right.fixed.px,
                    percent: left.fixed.percent + sign * right.fixed.percent,
                },
            })),
            _ => None,
        }
    }

    fn scale(self, factor: f32) -> Self {
        match self {
            Self::Number(number) => Self::Number(number * factor),
            Self::Length(length) => Self::Length(RelativeLength {
                em: length.em * factor,
                fixed: Length {
                    px: length.fixed.px * factor,
                    percent: length.fixed.percent * factor,
                },
            }),
        }
    }

    fn multiply(self, other: Self) -> Option<Self> {
        match (self, other) {
            (Self::Number(factor), quantity) | (quantity, Self::Number(factor)) => {
                Some(quantity.scale(factor))
            }
            _ => None,
        }
    }

    fn divide(self, other: Self) -> Option<Self> {
        match other {
            Self::Number(divisor) if divisor != 0.0 => Some(self.scale(1.0 / divisor)),
            _ => None,
        }
    }

    /// Orders two quantities of the same type. Quantities that mix units only layout can compare
    /// have no order here.
    fn is_less_than(self, other: Self) -> Option<bool> {
        if matches!(self, Self::Number(_)) != matches!(other, Self::Number(_)) {
            return None;
        }
        let mut differing = self
            .terms()
            .into_iter()
            .zip(other.terms())
            .filter(|(left, right)| *left != 0.0 || *right != 0.0);
        let Some((left, right)) = differing.next() else {
            return Some(false);
        };
        differing.next().is_none().then_some(left < right)
    }
}

pub(crate) fn parse_quantity(input: &mut Parser<'_>, context: &Context) -> Parse<Quantity> {
    let token = input.next()?.clone();
    match token {
        Token::Number { value, .. } => Ok(Quantity::Number(value)),
        Token::Percentage { unit_value, .. } => {
            Ok(Quantity::Length(Length::percent(unit_value * 100.0).into()))
        }
        Token::Dimension {
            value, ref unit, ..
        } => parse_dimension(value, unit, context),
        Token::Function(ref name) => match_ignore_ascii_case! { name,
            "calc" => input.parse_nested_block(|input| parse_sum(input, context)),
            "min" => input.parse_nested_block(|input| parse_extreme(input, context, true)),
            "max" => input.parse_nested_block(|input| parse_extreme(input, context, false)),
            "clamp" => input.parse_nested_block(|input| parse_clamp(input, context)),
            "pow" => input.parse_nested_block(|input| parse_power(input, context)),
            _ => unsupported(),
        },
        Token::Ident(ref name) => supported(context.channel(name).map(Quantity::Number)),
        _ => unsupported(),
    }
}

fn parse_dimension(value: f32, unit: &str, context: &Context) -> Parse<Quantity> {
    let viewport = |select: fn((f32, f32)) -> f32| {
        context.mark_contextual();
        context.viewport.map(|size| select(size) / 100.0)
    };
    let scale = match_ignore_ascii_case! { unit,
        "px" => Some(1.0),
        "in" => Some(96.0),
        "cm" => Some(96.0 / 2.54),
        "mm" => Some(96.0 / 25.4),
        "q" => Some(96.0 / 101.6),
        "pt" => Some(96.0 / 72.0),
        "pc" => Some(16.0),
        "rem" => {
            context.mark_contextual();
            Some(context.root_font_size)
        },
        "em" | "ch" | "ex" => {
            context.mark_contextual();
            // CSS says half an em where nobody measures the font.
            let ems = if unit.eq_ignore_ascii_case("em") { value } else { value / 2.0 };
            return Ok(Quantity::Length(match context.font_size {
                Some(font_size) => RelativeLength::px(ems * font_size),
                None => RelativeLength::em(ems),
            }));
        },
        "vw" => viewport(|(width, _)| width),
        "vh" => viewport(|(_, height)| height),
        "vmin" => viewport(|(width, height)| width.min(height)),
        "vmax" => viewport(|(width, height)| width.max(height)),
        _ => None,
    };
    match scale {
        Some(scale) => Ok(Quantity::Length(RelativeLength::px(value * scale))),
        None => unsupported(),
    }
}

fn parse_sum(input: &mut Parser<'_>, context: &Context) -> Parse<Quantity> {
    let mut sum = parse_product(input, context)?;
    loop {
        let before = input.state();
        let is_spaced = matches!(input.next_including_whitespace(), Ok(Token::WhiteSpace(_)));
        let sign = match input.next() {
            Ok(Token::Delim('+')) if is_spaced => 1.0,
            Ok(Token::Delim('-')) if is_spaced => -1.0,
            _ => {
                input.reset(&before);
                return Ok(sum);
            }
        };
        input.expect_whitespace()?;
        let operand = parse_product(input, context)?;
        sum = supported(sum.add(operand, sign))?;
    }
}

fn parse_product(input: &mut Parser<'_>, context: &Context) -> Parse<Quantity> {
    let mut product = parse_operand(input, context)?;
    loop {
        let before = input.state();
        let combine = match input.next() {
            Ok(Token::Delim('*')) => Quantity::multiply,
            Ok(Token::Delim('/')) => Quantity::divide,
            _ => {
                input.reset(&before);
                return Ok(product);
            }
        };
        let operand = parse_operand(input, context)?;
        product = supported(combine(product, operand))?;
    }
}

fn parse_operand(input: &mut Parser<'_>, context: &Context) -> Parse<Quantity> {
    if input
        .try_parse(|input| input.expect_parenthesis_block())
        .is_ok()
    {
        return input.parse_nested_block(|input| parse_sum(input, context));
    }
    parse_quantity(input, context)
}

fn parse_extreme(input: &mut Parser<'_>, context: &Context, minimum: bool) -> Parse<Quantity> {
    let operands = input.parse_comma_separated(|input| parse_sum(input, context))?;
    let mut operands = operands.into_iter();
    let mut extreme = supported(operands.next())?;
    for operand in operands {
        if supported(operand.is_less_than(extreme))? == minimum {
            extreme = operand;
        }
    }
    Ok(extreme)
}

fn parse_clamp(input: &mut Parser<'_>, context: &Context) -> Parse<Quantity> {
    let low = parse_sum(input, context)?;
    input.expect_comma()?;
    let value = parse_sum(input, context)?;
    input.expect_comma()?;
    let high = parse_sum(input, context)?;
    let capped = if supported(high.is_less_than(value))? {
        high
    } else {
        value
    };
    Ok(if supported(capped.is_less_than(low))? {
        low
    } else {
        capped
    })
}

fn parse_power(input: &mut Parser<'_>, context: &Context) -> Parse<Quantity> {
    let base = parse_sum(input, context)?;
    input.expect_comma()?;
    let exponent = parse_sum(input, context)?;
    match (base, exponent) {
        (Quantity::Number(base), Quantity::Number(exponent)) => {
            Ok(Quantity::Number(base.powf(exponent)))
        }
        _ => unsupported(),
    }
}

fn supported<T>(value: Option<T>) -> Parse<T> {
    value.map_or_else(unsupported, Ok)
}

pub(crate) fn parse_number(input: &mut Parser<'_>, context: &Context) -> Parse<f32> {
    match parse_quantity(input, context)? {
        Quantity::Number(number) if number.is_finite() => Ok(number),
        _ => unsupported(),
    }
}

pub(crate) fn parse_percentage(input: &mut Parser<'_>, context: &Context) -> Parse<f32> {
    match parse_quantity(input, context)? {
        Quantity::Length(RelativeLength {
            em: 0.0,
            fixed: Length { px: 0.0, percent },
        }) if percent.is_finite() => Ok(percent),
        _ => unsupported(),
    }
}
