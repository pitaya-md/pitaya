use cssparser::color::{parse_hash_color, parse_named_color};
use cssparser::{Parser, Token, match_ignore_ascii_case};

use super::convert::{Space, SpaceColor};
use super::mix::parse_color_mix;
use crate::Color;
use crate::calc::{Quantity, parse_quantity};
use crate::diagnostic::Parse;
use crate::length::{Length, RelativeLength};
use crate::parse::{Context, unsupported};

pub(super) fn parse_color(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    let token = input.next()?.clone();
    match token {
        Token::Hash(ref digits) | Token::IDHash(ref digits) => {
            match parse_hash_color(digits.as_bytes()) {
                Ok((red, green, blue, alpha)) => {
                    let hex = u32::from_be_bytes([0, red, green, blue]);
                    Ok(Color::rgba(hex, alpha).into())
                }
                Err(()) => unsupported(),
            }
        }
        Token::Ident(ref name) => parse_keyword(name, context),
        Token::Function(ref name) => match_ignore_ascii_case! { name,
            "rgb" | "rgba" => parse_function(input, context, Space::Srgb, parse_rgb),
            "hsl" | "hsla" => parse_function(input, context, Space::Hsl, parse_hsl),
            "hwb" => parse_function(input, context, Space::Hwb, parse_hwb),
            "oklab" => parse_function(input, context, Space::Oklab, parse_oklab),
            "oklch" => parse_function(input, context, Space::Oklch, parse_oklch),
            "color-mix" => input.parse_nested_block(|input| parse_color_mix(input, context)),
            _ => unsupported(),
        },
        _ => unsupported(),
    }
}

fn parse_function(
    input: &mut Parser<'_>,
    context: &Context,
    space: Space,
    parse: fn(&mut Parser<'_>, &Context) -> Parse<SpaceColor>,
) -> Parse<SpaceColor> {
    input.parse_nested_block(|input| {
        let is_relative = input.try_parse(|input| input.expect_ident_matching("from"));
        if is_relative.is_err() {
            return parse(input, context);
        }
        let origin = parse_color(input, context)?;
        context.with_channels(origin.relative_channels(space), || parse(input, context))
    })
}

fn parse_keyword(name: &str, context: &Context) -> Parse<SpaceColor> {
    if name.eq_ignore_ascii_case("transparent") {
        return Ok(Color::TRANSPARENT.into());
    }
    if name.eq_ignore_ascii_case("currentcolor") {
        context.mark_contextual();
        return match context.current_color {
            Some(color) => Ok(color.into()),
            None => unsupported(),
        };
    }
    match parse_named_color(name) {
        Ok((red, green, blue)) => Ok(Color::rgb(u32::from_be_bytes([0, red, green, blue])).into()),
        Err(()) => unsupported(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Component {
    Missing,
    Number(f64),
    Percentage(f64),
}

impl Component {
    fn value(self, full: f64) -> Option<f64> {
        match self {
            Self::Missing => None,
            Self::Number(number) => Some(number),
            Self::Percentage(percentage) => Some(percentage / 100.0 * full),
        }
    }
}

struct Arguments {
    components: [Component; 3],
    alpha: Component,
    is_legacy: bool,
}

impl Arguments {
    fn into_color(self, space: Space, components: [Option<f64>; 3]) -> SpaceColor {
        SpaceColor {
            space,
            components,
            alpha: self.alpha.value(1.0).map(|alpha| alpha.clamp(0.0, 1.0)),
        }
    }
}

type ParseComponent = fn(&mut Parser<'_>, &Context) -> Parse<Component>;

fn parse_arguments(
    input: &mut Parser<'_>,
    context: &Context,
    [first, second, third]: [ParseComponent; 3],
) -> Parse<Arguments> {
    let origin_alpha = context.channel("alpha");
    let first = first(input, context)?;
    let is_legacy = input.try_parse(|input| input.expect_comma()).is_ok();
    if is_legacy && origin_alpha.is_some() {
        return unsupported();
    }
    let second = second(input, context)?;
    if is_legacy {
        input.expect_comma()?;
    }
    let third = third(input, context)?;
    let alpha = if input.is_exhausted() {
        Component::Number(origin_alpha.unwrap_or(1.0).into())
    } else {
        if is_legacy {
            input.expect_comma()?;
        } else {
            input.expect_delim('/')?;
        }
        parse_component(input, context)?
    };
    let components = [first, second, third];
    if is_legacy && (components.contains(&Component::Missing) || alpha == Component::Missing) {
        return unsupported();
    }
    Ok(Arguments {
        components,
        alpha,
        is_legacy,
    })
}

fn parse_component(input: &mut Parser<'_>, context: &Context) -> Parse<Component> {
    if input
        .try_parse(|input| input.expect_ident_matching("none"))
        .is_ok()
    {
        return Ok(Component::Missing);
    }
    match parse_quantity(input, context)? {
        Quantity::Number(number) if number.is_finite() => Ok(Component::Number(number.into())),
        Quantity::Length(RelativeLength {
            em: 0.0,
            fixed: Length { px: 0.0, percent },
        }) if percent.is_finite() => Ok(Component::Percentage(percent.into())),
        _ => unsupported(),
    }
}

fn parse_hue(input: &mut Parser<'_>, context: &Context) -> Parse<Component> {
    let angle = input.try_parse(|input| match input.next()? {
        Token::Dimension { value, unit, .. } => {
            let degrees = match_ignore_ascii_case! { unit,
                "deg" => 1.0,
                "grad" => 0.9,
                "rad" => 180.0 / std::f64::consts::PI,
                "turn" => 360.0,
                _ => return unsupported(),
            };
            Ok(Component::Number(f64::from(*value) * degrees))
        }
        _ => unsupported(),
    });
    if angle.is_ok() {
        return angle;
    }
    match parse_component(input, context)? {
        Component::Percentage(_) => unsupported(),
        component => Ok(component),
    }
}

fn parse_rgb(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    let arguments = parse_arguments(input, context, [parse_component; 3])?;
    let is_percentage = |component: &Component| matches!(component, Component::Percentage(_));
    let percentages = arguments.components.iter().filter(|c| is_percentage(c));
    if arguments.is_legacy && !matches!(percentages.count(), 0 | 3) {
        return unsupported();
    }
    let components = arguments
        .components
        .map(|component| component.value(255.0))
        .map(|value| value.map(|value| (value / 255.0).clamp(0.0, 1.0)));
    Ok(arguments.into_color(Space::Srgb, components))
}

fn parse_hue_and_shares(
    input: &mut Parser<'_>,
    context: &Context,
    space: Space,
) -> Parse<SpaceColor> {
    let arguments = parse_arguments(
        input,
        context,
        [parse_hue, parse_component, parse_component],
    )?;
    let [hue, first, second] = arguments.components;
    let is_number = |component| matches!(component, Component::Number(_));
    if arguments.is_legacy && (space == Space::Hwb || is_number(first) || is_number(second)) {
        return unsupported();
    }
    let share = |component: Component| {
        component
            .value(100.0)
            .map(|share| (share / 100.0).clamp(0.0, 1.0))
    };
    let components = [hue.value(360.0), share(first), share(second)];
    Ok(arguments.into_color(space, components))
}

fn parse_hsl(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    parse_hue_and_shares(input, context, Space::Hsl)
}

fn parse_hwb(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    parse_hue_and_shares(input, context, Space::Hwb)
}

const OK_CHROMA_FULL: f64 = 0.4;

fn parse_oklab(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    let arguments = parse_modern_arguments(input, context, [parse_component; 3])?;
    let [lightness, a, b] = arguments.components;
    let components = [
        ok_lightness(lightness),
        a.value(OK_CHROMA_FULL),
        b.value(OK_CHROMA_FULL),
    ];
    Ok(arguments.into_color(Space::Oklab, components))
}

fn parse_oklch(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    let arguments = parse_modern_arguments(
        input,
        context,
        [parse_component, parse_component, parse_hue],
    )?;
    let [lightness, chroma, hue] = arguments.components;
    let components = [
        ok_lightness(lightness),
        chroma.value(OK_CHROMA_FULL).map(|chroma| chroma.max(0.0)),
        hue.value(360.0),
    ];
    Ok(arguments.into_color(Space::Oklch, components))
}

fn ok_lightness(component: Component) -> Option<f64> {
    component
        .value(1.0)
        .map(|lightness| lightness.clamp(0.0, 1.0))
}

fn parse_modern_arguments(
    input: &mut Parser<'_>,
    context: &Context,
    parsers: [ParseComponent; 3],
) -> Parse<Arguments> {
    let arguments = parse_arguments(input, context, parsers)?;
    if arguments.is_legacy {
        return unsupported();
    }
    Ok(arguments)
}
