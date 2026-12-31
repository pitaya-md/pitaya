use std::fmt;

use cssparser::{Parser, match_ignore_ascii_case};

use crate::diagnostic::Parse;
use crate::length::{Sign, parse_length};
use crate::parse::{Context, ParseValue, unsupported};
use crate::transform::parse_angle;
use crate::{Color, Keyword, Length, Longhand, Value};

/// A linear gradient between two colors. One with more stops is accepted when two show the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    /// Clockwise in degrees, where 0 goes to the top. A gradient to a corner has the angle that it
    /// has in a square.
    pub angle: f32,
    pub from: GradientStop,
    pub to: GradientStop,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub color: Color,
    /// From 0 at the start of the box to 1 at its end.
    pub position: f32,
}

/// Where the image of a background is as large as `width` and `height` say, `None` is `auto`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackgroundSize {
    Cover,
    Contain,
    Sides {
        width: Option<Length>,
        height: Option<Length>,
    },
}

impl BackgroundSize {
    /// Whether an image without a size of its own, which a gradient is, fills the box.
    pub fn fills(self) -> bool {
        let is_full = |side: Option<Length>| side.is_none_or(|side| side == Length::percent(100.));
        match self {
            Self::Cover | Self::Contain => true,
            Self::Sides { width, height } => is_full(width) && is_full(height),
        }
    }
}

/// How far a channel can be from the color that a gradient has there.
const TOLERANCE: f32 = 0.03;

impl Gradient {
    /// The gradient of an element, with the background color behind it. `None` when it does not fill
    /// the element.
    pub fn of_background<'a>(get: impl Fn(Longhand) -> Option<&'a Value>) -> Option<Self> {
        let Some(Value::Gradient(gradient)) = get(Longhand::BackgroundImage) else {
            return None;
        };
        let fills = match get(Longhand::BackgroundSize) {
            Some(Value::BackgroundSize(size)) => size.fills(),
            _ => true,
        };
        let is_cut = matches!(
            get(Longhand::BackgroundClip),
            Some(Value::Keyword(Keyword::Text | Keyword::ContentBox))
        );
        if !fills || is_cut {
            return None;
        }
        Some(match get(Longhand::BackgroundColor) {
            Some(Value::Color(behind)) => gradient.map(|color| over(color, *behind)),
            _ => *gradient,
        })
    }

    /// The color at `position`, which goes from 0 to 1.
    pub fn color_at(&self, position: f32) -> Color {
        let length = self.to.position - self.from.position;
        let share = match length > 0. {
            true => ((position - self.from.position) / length).clamp(0., 1.),
            false => f32::from(position >= self.to.position),
        };
        self.to.color.mix(self.from.color, share * 100.)
    }

    /// The colors along the gradient, with both ends.
    pub fn samples(&self) -> [Color; 5] {
        [0., 0.25, 0.5, 0.75, 1.].map(|position| self.color_at(position))
    }

    pub fn map(self, change: impl Fn(Color) -> Color) -> Self {
        let change = |stop: GradientStop| GradientStop {
            color: change(stop.color),
            ..stop
        };
        Self {
            from: change(self.from),
            to: change(self.to),
            ..self
        }
    }

    fn new(angle: f32, stops: &[GradientStop]) -> Option<Self> {
        let (first, last) = (stops.first()?, stops.last()?);
        let mut starts = stops.iter();
        let start = starts.position(|stop| !is_close(stop.color, first.color));
        let ends = stops
            .iter()
            .rposition(|stop| !is_close(stop.color, last.color));
        let from = start.map_or(first, |index| &stops[index - 1]);
        let to = ends.map_or(last, |index| &stops[index + 1]);
        // CSS mixes colors by their opacity, so that a transparent one has no color of its own.
        let color = |own: Color, other: Color| match own.alpha == 0. {
            true => Color { alpha: 0., ..other },
            false => own,
        };
        let gradient = Self {
            angle,
            from: GradientStop {
                color: color(first.color, last.color),
                ..*from
            },
            to: GradientStop {
                color: color(last.color, first.color),
                ..*to
            },
        };
        let is_step = from.position >= to.position;
        let fits = |stop: &GradientStop| is_close(gradient.color_at(stop.position), stop.color);
        (is_step
            && stops
                .iter()
                .all(|stop| is_close(stop.color, first.color) || is_close(stop.color, last.color))
            || stops.iter().all(fits))
        .then_some(gradient)
    }
}

fn over(color: Color, behind: Color) -> Color {
    let alpha = color.alpha + behind.alpha * (1. - color.alpha);
    if alpha == 0. {
        return color;
    }
    let channel = |own: f32, behind_it: f32| {
        (own * color.alpha + behind_it * behind.alpha * (1. - color.alpha)) / alpha
    };
    Color {
        red: channel(color.red, behind.red),
        green: channel(color.green, behind.green),
        blue: channel(color.blue, behind.blue),
        alpha,
    }
}

fn is_close(one: Color, other: Color) -> bool {
    let shown = |color: Color| {
        let Color {
            red,
            green,
            blue,
            alpha,
        } = color;
        [red * alpha, green * alpha, blue * alpha, alpha]
    };
    let mut channels = shown(one).into_iter().zip(shown(other));
    channels.all(|(one, other)| (one - other).abs() <= TOLERANCE)
}

impl ParseValue for Gradient {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        input.expect_function_matching("linear-gradient")?;
        input.parse_nested_block(|input| {
            let direction = input.try_parse(|input| {
                let angle = parse_direction(input)?;
                input.expect_comma()?;
                Ok::<_, cssparser::ParseError<_>>(angle)
            });
            let stops = input.parse_comma_separated(|input| parse_stop(input, context))?;
            if stops.len() < 2 {
                return unsupported();
            }
            let stops = placed(stops);
            Self::new(direction.unwrap_or(180.), &stops).map_or_else(unsupported, Ok)
        })
    }
}

fn parse_direction(input: &mut Parser<'_>) -> Parse<f32> {
    if input
        .try_parse(|input| input.expect_ident_matching("to"))
        .is_err()
    {
        return parse_angle(input);
    }
    let (mut x, mut y) = (0, 0);
    while !input.is_exhausted() {
        let Ok(side) = input.try_parse(Parser::expect_ident_cloned) else {
            break;
        };
        match_ignore_ascii_case! { &side,
            "left" if x == 0 => x = -1,
            "right" if x == 0 => x = 1,
            "top" if y == 0 => y = -1,
            "bottom" if y == 0 => y = 1,
            _ => return unsupported(),
        }
    }
    match (x, y) {
        (0, 0) => unsupported(),
        (x, y) => Ok((x as f32).atan2(-y as f32).to_degrees().rem_euclid(360.)),
    }
}

type Placed = (Color, Vec<f32>);

fn parse_stop(input: &mut Parser<'_>, context: &Context) -> Parse<Placed> {
    let color = Color::parse(input, context)?;
    let mut positions = Vec::new();
    while positions.len() < 2 && !input.is_exhausted() {
        let position = parse_length(input, context, Sign::Any)?;
        // How long the gradient is depends on the box.
        if position.px != 0. {
            return unsupported();
        }
        positions.push(position.percent / 100.);
    }
    Ok((color, positions))
}

/// Gives each stop a position, as CSS does for those without one or with one before another.
fn placed(stops: Vec<Placed>) -> Vec<GradientStop> {
    let mut placed: Vec<(Color, Option<f32>)> = stops
        .into_iter()
        .flat_map(|(color, positions)| match positions.is_empty() {
            true => vec![(color, None)],
            false => positions
                .into_iter()
                .map(|position| (color, Some(position)))
                .collect(),
        })
        .collect();
    let last = placed.len() - 1;
    placed[0].1.get_or_insert(0.);
    placed[last].1.get_or_insert(1.);
    let mut least = f32::NEG_INFINITY;
    for position in placed
        .iter_mut()
        .filter_map(|(_, position)| position.as_mut())
    {
        least = least.max(*position);
        *position = least;
    }
    let mut stops: Vec<GradientStop> = Vec::with_capacity(placed.len());
    for (index, (color, position)) in placed.iter().enumerate() {
        let position = position.unwrap_or_else(|| {
            let mut known = placed[index..].iter().enumerate();
            let next = known.find_map(|(steps, (_, position))| Some((steps, (*position)?)));
            let before = stops.last().map_or(0., |stop| stop.position);
            next.map_or(before, |(steps, next)| {
                before + (next - before) / (steps + 1) as f32
            })
        });
        stops.push(GradientStop {
            color: *color,
            position,
        });
    }
    stops
}

impl ParseValue for BackgroundSize {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        let keyword = input.try_parse(|input| {
            let name = input.expect_ident_cloned()?;
            match_ignore_ascii_case! { &name,
                "cover" => Ok(Self::Cover),
                "contain" => Ok(Self::Contain),
                _ => unsupported(),
            }
        });
        if keyword.is_ok() {
            return keyword;
        }
        let side = |input: &mut Parser<'_>| -> Parse<Option<Length>> {
            if input
                .try_parse(|input| input.expect_ident_matching("auto"))
                .is_ok()
            {
                return Ok(None);
            }
            parse_length(input, context, Sign::NonNegative).map(Some)
        };
        Ok(Self::Sides {
            width: side(input)?,
            height: input.try_parse(side).unwrap_or(None),
        })
    }
}

impl fmt::Display for Gradient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { angle, from, to } = self;
        write!(formatter, "linear-gradient({angle}deg, {from}, {to})")
    }
}

impl fmt::Display for GradientStop {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {}%", self.color, self.position * 100.)
    }
}

impl fmt::Display for BackgroundSize {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = |side: Option<Length>| side.map_or("auto".to_owned(), |side| side.to_string());
        match *self {
            Self::Cover => formatter.write_str("cover"),
            Self::Contain => formatter.write_str("contain"),
            Self::Sides { width, height } => {
                write!(formatter, "{} {}", side(width), side(height))
            }
        }
    }
}
