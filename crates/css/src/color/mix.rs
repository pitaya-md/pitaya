use cssparser::{Parser, match_ignore_ascii_case};

use super::convert::{Channel, Space, SpaceColor};
use super::syntax::parse_color;
use crate::calc::parse_percentage;
use crate::diagnostic::Parse;
use crate::parse::{Context, unsupported};

#[derive(Clone, Copy)]
pub(super) enum HuePath {
    Shorter,
    Longer,
    Increasing,
    Decreasing,
}

pub(super) fn parse_color_mix(input: &mut Parser<'_>, context: &Context) -> Parse<SpaceColor> {
    let (space, path) = if input
        .try_parse(|input| input.expect_ident_matching("in"))
        .is_ok()
    {
        let method = parse_method(input)?;
        input.expect_comma()?;
        method
    } else {
        (Space::Oklab, HuePath::Shorter)
    };
    let (first, first_share) = parse_operand(input, context)?;
    input.expect_comma()?;
    let (second, second_share) = parse_operand(input, context)?;

    let (first_share, second_share) = match (first_share, second_share) {
        (None, None) => (50.0, 50.0),
        (Some(first), None) => (first, 100.0 - first),
        (None, Some(second)) => (100.0 - second, second),
        (Some(first), Some(second)) => (first, second),
    };
    let total = first_share + second_share;
    let first_weight = if total == 0.0 {
        0.5
    } else {
        first_share / total
    };
    let mut mixed = interpolate(
        first.for_mixing_in(space),
        second.for_mixing_in(space),
        first_weight,
        path,
    );
    if total < 100.0 {
        mixed.alpha = mixed.alpha.map(|alpha| alpha * total / 100.0);
    }
    Ok(mixed)
}

fn parse_method(input: &mut Parser<'_>) -> Parse<(Space, HuePath)> {
    let space = input.expect_ident_cloned()?;
    let space = match_ignore_ascii_case! { &space,
        "srgb" => Space::Srgb,
        "srgb-linear" => Space::SrgbLinear,
        "hsl" => Space::Hsl,
        "hwb" => Space::Hwb,
        "oklab" => Space::Oklab,
        "oklch" => Space::Oklch,
        _ => return unsupported(),
    };
    if !space.channels().contains(&Channel::Hue) {
        return Ok((space, HuePath::Shorter));
    }
    let Ok(path) = input.try_parse(|input| input.expect_ident_cloned()) else {
        return Ok((space, HuePath::Shorter));
    };
    let path = match_ignore_ascii_case! { &path,
        "shorter" => HuePath::Shorter,
        "longer" => HuePath::Longer,
        "increasing" => HuePath::Increasing,
        "decreasing" => HuePath::Decreasing,
        _ => return unsupported(),
    };
    input.expect_ident_matching("hue")?;
    Ok((space, path))
}

fn parse_operand(input: &mut Parser<'_>, context: &Context) -> Parse<(SpaceColor, Option<f64>)> {
    let share = |input: &mut Parser<'_>| input.try_parse(|input| parse_share(input, context)).ok();
    let before = share(input);
    let color = parse_color(input, context)?;
    let share = if before.is_some() {
        before
    } else {
        share(input)
    };
    Ok((color, share))
}

/// Math functions are clamped to the range that literals must be in.
fn parse_share(input: &mut Parser<'_>, context: &Context) -> Parse<f64> {
    let start = input.position();
    let share = f64::from(parse_percentage(input, context)?);
    let is_math = input.slice_from(start).ends_with(')');
    if !is_math && !(0.0..=100.0).contains(&share) {
        return unsupported();
    }
    Ok(share.clamp(0.0, 100.0))
}

pub(super) fn interpolate(
    first: SpaceColor,
    second: SpaceColor,
    weight: f64,
    path: HuePath,
) -> SpaceColor {
    let blend = |first: f64, second: f64| first * weight + second * (1.0 - weight);
    let alpha = match (first.alpha, second.alpha) {
        (Some(first), Some(second)) => Some(blend(first, second)),
        (first, second) => first.or(second),
    };
    let first_alpha = first.alpha.or(second.alpha).unwrap_or(1.0);
    let second_alpha = second.alpha.or(first.alpha).unwrap_or(1.0);

    let mut components = [None; 3];
    for (index, channel) in first.space.channels().into_iter().enumerate() {
        let first = first.components[index].or(second.components[index]);
        let second = second.components[index].or(first);
        components[index] = match (first, second) {
            (Some(first), Some(second)) if channel == Channel::Hue => {
                let (first, second) = fix_up_hues(first, second, path);
                Some(blend(first, second).rem_euclid(360.0))
            }
            (Some(first), Some(second)) => {
                let premultiplied = blend(first * first_alpha, second * second_alpha);
                match alpha {
                    Some(alpha) if alpha > 0.0 => Some(premultiplied / alpha),
                    Some(_) => Some(premultiplied),
                    None => Some(blend(first, second)),
                }
            }
            _ => None,
        };
    }
    SpaceColor {
        space: first.space,
        components,
        alpha,
    }
}

fn fix_up_hues(first: f64, second: f64, path: HuePath) -> (f64, f64) {
    let first = first.rem_euclid(360.0);
    let second = second.rem_euclid(360.0);
    let difference = second - first;
    match path {
        HuePath::Shorter if difference > 180.0 => (first + 360.0, second),
        HuePath::Shorter if difference < -180.0 => (first, second + 360.0),
        HuePath::Longer if difference > 0.0 && difference < 180.0 => (first + 360.0, second),
        HuePath::Longer if difference > -180.0 && difference <= 0.0 => (first, second + 360.0),
        HuePath::Increasing if difference < 0.0 => (first, second + 360.0),
        HuePath::Decreasing if difference > 0.0 => (first + 360.0, second),
        _ => (first, second),
    }
}
