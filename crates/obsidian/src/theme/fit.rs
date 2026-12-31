//! Finds how a value of the page follows a color or a number, from a few that were tried.

use css::Color;

use super::style_settings::parse_color;

/// How far apart two channels of a color can be, because colors are written with whole numbers.
const CLOSE_CHANNEL: f32 = 2.5;
/// Where the colors and the numbers that are tried stand.
const STEPS: [f32; 3] = [0., 0.16, 0.3];

pub(super) enum Probes {
    Colors([Color; 3]),
    Numbers {
        values: [f64; 3],
        unit: String,
        /// How many pixels an `em` of the page has.
        text_size: f64,
    },
}

/// A value that has the variable of the option in place of what follows it.
pub(super) struct Fit {
    pub value: String,
}

/// Stands for the variable until the option has its name.
pub(super) const VARIABLE: &str = "var(--option)";

impl Fit {
    pub(super) fn follows(value: &str) -> bool {
        value.contains(VARIABLE)
    }
}

impl Probes {
    /// Colors near one, because a theme can treat those that are far away in another way.
    pub(super) fn colors(color: Color) -> Self {
        let toward = |channel: f32, step: f32| match channel < 0.5 {
            true => channel + step,
            false => channel - step,
        };
        Self::Colors(STEPS.map(|step| {
            let color = Color {
                red: toward(color.red, step),
                green: toward(color.green, step * 0.8),
                blue: toward(color.blue, step * 0.6),
                alpha: color.alpha,
            };
            // The page writes whole numbers too.
            parse_color(&color.to_string()).unwrap_or(color)
        }))
    }

    pub(super) fn numbers(default: f64, min: f64, max: f64, text_size: f32, unit: &str) -> Self {
        let room = max - default;
        let far = match room >= default - min {
            true => room,
            false => min - default,
        };
        let values = STEPS.map(|step| {
            let value = default + far * f64::from(step);
            (value * 1000.).round() / 1000.
        });
        Self::Numbers {
            values,
            unit: unit.to_owned(),
            text_size: text_size.into(),
        }
    }

    pub(super) fn as_colors(&self) -> &[Color] {
        match self {
            Self::Colors(colors) => colors,
            Self::Numbers { .. } => &[],
        }
    }

    pub(super) fn as_numbers(&self) -> &[f64] {
        match self {
            Self::Numbers { values, .. } => values,
            Self::Colors(_) => &[],
        }
    }

    /// `values` are what one property has with each of the probes.
    pub(super) fn fit(&self, values: &[&str]) -> Option<Fit> {
        let stops: Option<Vec<_>> = values.iter().map(|value| stops_of(value)).collect();
        if let Some(stops) = stops.filter(|stops| !stops.is_empty()) {
            let Fit { value } = self.fit(&stops)?;
            return Some(Fit {
                value: format!("{GRADIENT}{value})"),
            });
        }
        let tokens: Vec<_> = values.iter().map(|value| tokens(value)).collect();
        let first = tokens.first()?;
        if tokens.iter().any(|tokens| tokens.len() != first.len()) {
            return None;
        }
        let fitted: Option<Vec<_>> = (0..first.len())
            .map(|index| {
                let tokens: Vec<_> = tokens.iter().map(|tokens| tokens[index]).collect();
                if tokens.iter().all(|token| *token == tokens[0]) {
                    return Some(tokens[0].to_owned());
                }
                match self {
                    Self::Colors(colors) => fit_color(colors, &tokens),
                    Self::Numbers {
                        values,
                        unit,
                        text_size,
                    } => fit_number(values, unit, *text_size, &tokens),
                }
            })
            .collect();
        Some(Fit {
            value: fitted?.join(" "),
        })
    }
}

const GRADIENT: &str = "linear-gradient(";

fn stops_of(value: &str) -> Option<&str> {
    value.strip_prefix(GRADIENT)?.strip_suffix(')')
}

/// The words of a value, where what is in parentheses is of one word.
fn tokens(value: &str) -> Vec<&str> {
    let mut depth = 0;
    let words = value.split(|letter| {
        match letter {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        letter == ' ' && depth == 0
    });
    words.collect()
}

fn channels(color: Color) -> [f32; 3] {
    [color.red, color.green, color.blue].map(|channel| channel * 255.)
}

fn fit_color(inputs: &[Color; 3], outputs: &[&str]) -> Option<String> {
    let outputs: Option<Vec<_>> = outputs.iter().map(|output| parse_color(output)).collect();
    let outputs = outputs?;
    let is_close = |ours: [f32; 3], theirs: [f32; 3]| {
        let mut pairs = ours.iter().zip(theirs);
        pairs.all(|(ours, theirs)| (ours - theirs).abs() <= CLOSE_CHANNEL)
    };
    let alpha = outputs.first()?.alpha;
    if outputs
        .iter()
        .any(|output| (output.alpha - alpha).abs() > 0.01)
    {
        return None;
    }
    let pairs = || inputs.iter().zip(&outputs);
    if pairs().all(|(input, output)| is_close(channels(*input), channels(*output))) {
        let share = alpha / inputs[0].alpha;
        if (share - 1.).abs() < 0.01 {
            return Some(VARIABLE.to_owned());
        }
        let share = rounded((share * 100.).into(), 1);
        return (share < 100.)
            .then(|| format!("color-mix(in srgb, {VARIABLE} {share}%, transparent)"));
    }
    if alpha < 1. || inputs[0].alpha < 1. {
        return None;
    }
    let (first, last) = (channels(inputs[0]), channels(inputs[2]));
    let (from, to) = (channels(outputs[0]), channels(outputs[2]));
    let moved: f32 = (0..3)
        .map(|index| (last[index] - first[index]).powi(2))
        .sum();
    let followed: f32 = (0..3)
        .map(|index| (last[index] - first[index]) * (to[index] - from[index]))
        .sum();
    let share = followed / moved;
    if !(0.02..0.99).contains(&share) {
        return None;
    }
    let rest = [0, 1, 2].map(|index| (from[index] - share * first[index]) / (1. - share));
    if rest.iter().any(|channel| !(-4. ..=259.).contains(channel)) {
        return None;
    }
    let rest = rest.map(|channel| channel.clamp(0., 255.));
    let is_right = pairs().all(|(input, output)| {
        let input = channels(*input);
        let ours = [0, 1, 2].map(|index| share * input[index] + (1. - share) * rest[index]);
        is_close(ours, channels(*output))
    });
    let [red, green, blue] = rest.map(|channel| channel / 255.);
    let rest = Color {
        red,
        green,
        blue,
        alpha: 1.,
    };
    let share = rounded((share * 100.).into(), 1);
    is_right.then(|| format!("color-mix(in srgb, {VARIABLE} {share}%, {rest})"))
}

fn fit_number(inputs: &[f64; 3], unit: &str, text_size: f64, outputs: &[&str]) -> Option<String> {
    let outputs: Option<Vec<_>> = outputs.iter().map(|output| number(output)).collect();
    let outputs = outputs?;
    let (_, output_unit) = *outputs.first()?;
    if outputs.iter().any(|(_, unit)| *unit != output_unit) {
        return None;
    }
    let (first, last) = (outputs[0].0, outputs[2].0);
    let factor = (last - first) / (inputs[2] - inputs[0]);
    let rest = first - factor * inputs[0];
    let is_right = inputs.iter().zip(&outputs).all(|(input, (output, _))| {
        let error = (factor * input + rest - output).abs();
        error <= 0.01 + output.abs() * 0.005
    });
    if !is_right || !factor.is_finite() {
        return None;
    }
    let relative = ["em", "rem"];
    // What the factor is for a variable that has a unit already.
    let factor = match (unit, output_unit) {
        ("", "") => rounded(factor, 4).to_string(),
        ("px" | "em" | "rem", own) if own == unit => rounded(factor, 4).to_string(),
        ("px", own) if relative.contains(&own) => rounded(factor * text_size, 4).to_string(),
        (own, "px") if relative.contains(&own) => rounded(factor / text_size, 4).to_string(),
        ("em", "rem") | ("rem", "em") => rounded(factor, 4).to_string(),
        ("px" | "em" | "rem" | "%", _) => return None,
        (_, own) => format!("{}{own}", rounded(factor, 4)),
    };
    let rest = rounded(rest, 3);
    if rest == 0. && factor == "1" {
        return Some(VARIABLE.to_owned());
    }
    Some(match rest == 0. {
        true => format!("calc({VARIABLE} * {factor})"),
        false => format!("calc({VARIABLE} * {factor} + {rest}{output_unit})"),
    })
}

fn number(text: &str) -> Option<(f64, &str)> {
    let is_unit = |letter: char| letter.is_ascii_alphabetic() || letter == '%';
    let end = text.find(is_unit).unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    Some((number.parse().ok()?, unit))
}

fn rounded(number: f64, digits: i32) -> f64 {
    let scale = 10f64.powi(digits);
    (number * scale).round() / scale
}
