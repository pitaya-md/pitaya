mod convert;
mod mix;
mod syntax;

use std::fmt;

use cssparser::Parser;

use crate::diagnostic::Parse;
use crate::parse::{Context, ParseValue};

/// A non-premultiplied sRGB color. Channels are in `0.0..=1.0` for colors inside the sRGB gamut
/// and exceed that range for wider ones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

impl Color {
    pub const BLACK: Self = Self::rgb(0x000000);
    pub const TRANSPARENT: Self = Self::rgba(0x000000, 0.0);

    /// The same saturation and lightness of HSL in another hue.
    pub fn with_hue(self, degrees: f32) -> Self {
        let channels = [self.red, self.green, self.blue].map(f64::from);
        let [_, saturation, lightness] = convert::srgb_to_hsl(channels);
        let rotated = convert::hsl_to_srgb([degrees.into(), saturation, lightness]);
        let [red, green, blue] = rotated.map(|channel| channel as f32);
        Self {
            red,
            green,
            blue,
            alpha: self.alpha,
        }
    }

    pub const fn rgb(hex: u32) -> Self {
        Self::rgba(hex, 1.0)
    }

    pub const fn rgba(hex: u32, alpha: f32) -> Self {
        let [_, red, green, blue] = hex.to_be_bytes();
        Self {
            red: red as f32 / 255.0,
            green: green as f32 / 255.0,
            blue: blue as f32 / 255.0,
            alpha,
        }
    }

    /// What `color-mix(in srgb, self share%, other)` is, for a `share` in `0.0..=100.0`.
    pub fn mix(self, other: Self, share: f32) -> Self {
        mix::interpolate(
            self.into(),
            other.into(),
            f64::from(share) / 100.0,
            mix::HuePath::Shorter,
        )
        .to_srgb()
    }

    /// The contrast ratio of WCAG 2, from 1 to 21.
    pub fn contrast(self, other: Self) -> f32 {
        let (one, other) = (self.luminance(), other.luminance());
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    /// Black or white, whichever is easier to read on this color.
    pub fn readable_ink(self) -> Self {
        const DARK: Color = Color::rgb(0x0a0a09);
        const LIGHT: Color = Color::rgb(0xffffff);
        if self.contrast(DARK) >= self.contrast(LIGHT) {
            DARK
        } else {
            LIGHT
        }
    }

    /// The color, moved towards black or white until it stands out from the background.
    pub fn readable_on(self, background: Self, least_contrast: f32) -> Self {
        let ink = background.readable_ink();
        (0..20)
            .map(|step| ink.mix(self, step as f32 * 5.))
            .find(|color| color.contrast(background) >= least_contrast)
            .unwrap_or(ink)
    }

    fn luminance(self) -> f32 {
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(self.red) + 0.7152 * linear(self.green) + 0.0722 * linear(self.blue)
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        [self.red, self.green, self.blue, self.alpha]
            .map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
    }
}

/// Writes `#rrggbb`, or `rgba()` for translucent colors. React Native reads both.
impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [red, green, blue, _] = self.to_rgba8();
        if self.alpha >= 1.0 {
            return write!(formatter, "#{red:02x}{green:02x}{blue:02x}");
        }
        let alpha = (self.alpha.max(0.0) * 10_000.0).round() / 10_000.0;
        write!(formatter, "rgba({red}, {green}, {blue}, {alpha})")
    }
}

impl ParseValue for Color {
    fn parse(input: &mut Parser<'_>, context: &Context) -> Parse<Self> {
        Ok(syntax::parse_color(input, context)?.to_srgb())
    }
}
