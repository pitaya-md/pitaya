use crate::Color;
use crate::parse::Channels;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Space {
    Srgb,
    SrgbLinear,
    Hsl,
    Hwb,
    Oklab,
    Oklch,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Channel {
    Red,
    Green,
    Blue,
    Hue,
    Lightness,
    Colorfulness,
    Whiteness,
    Blackness,
    GreenRed,
    BlueYellow,
}

impl Space {
    pub(super) fn channels(self) -> [Channel; 3] {
        use Channel::*;
        match self {
            Self::Srgb | Self::SrgbLinear => [Red, Green, Blue],
            Self::Hsl => [Hue, Colorfulness, Lightness],
            Self::Hwb => [Hue, Whiteness, Blackness],
            Self::Oklab => [Lightness, GreenRed, BlueYellow],
            Self::Oklch => [Lightness, Colorfulness, Hue],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SpaceColor {
    pub(super) space: Space,
    pub(super) components: [Option<f64>; 3],
    pub(super) alpha: Option<f64>,
}

impl SpaceColor {
    pub(super) fn to_srgb(self) -> Color {
        let [red, green, blue] = self.components_in(Space::Srgb).map(|value| value as f32);
        Color {
            red,
            green,
            blue,
            alpha: self.alpha.unwrap_or(0.0) as f32,
        }
    }

    /// Converts for interpolation: a hue that means nothing becomes missing, and a missing
    /// component stays missing when the target space has an analogous one.
    pub(super) fn for_mixing_in(self, space: Space) -> Self {
        if self.space == space {
            return self;
        }
        let converted = self.components_in(space);
        let mut components = converted.map(Some);
        let is_gray = match space {
            Space::Hsl => converted[1] <= 1e-6,
            Space::Hwb => converted[1] + converted[2] >= 1.0 - 1e-6,
            Space::Oklch => converted[1] <= 4e-6,
            Space::Srgb | Space::SrgbLinear | Space::Oklab => false,
        };
        let changes_only_coordinates = matches!(
            (self.space, space),
            (Space::Oklab, Space::Oklch) | (Space::Oklch, Space::Oklab)
        );
        if changes_only_coordinates && matches!(self.components, [_, None, None]) {
            components = [components[0], None, None];
        }
        for (component, channel) in components.iter_mut().zip(space.channels()) {
            let was_missing = self
                .components
                .iter()
                .zip(self.space.channels())
                .any(|(source, analogous)| source.is_none() && analogous == channel);
            if was_missing || (is_gray && channel == Channel::Hue) {
                *component = None;
            }
        }
        Self {
            space,
            components,
            alpha: self.alpha,
        }
    }

    /// The channels as the function of `space` writes them.
    pub(super) fn relative_channels(self, space: Space) -> Channels {
        let (names, scale) = match space {
            Space::Srgb | Space::SrgbLinear => (["r", "g", "b"], [255.0; 3]),
            Space::Hsl => (["h", "s", "l"], [1.0, 100.0, 100.0]),
            Space::Hwb => (["h", "w", "b"], [1.0, 100.0, 100.0]),
            Space::Oklab => (["l", "a", "b"], [1.0; 3]),
            Space::Oklch => (["l", "c", "h"], [1.0; 3]),
        };
        let mut values = self.components_in(space);
        for (value, scale) in values.iter_mut().zip(scale) {
            *value *= scale;
        }
        Channels {
            names,
            values: values.map(|value| value as f32),
            alpha: self.alpha.unwrap_or(0.0) as f32,
        }
    }

    fn components_in(self, target: Space) -> [f64; 3] {
        let components = self.components.map(|component| component.unwrap_or(0.0));
        if self.space == target {
            return components;
        }
        let srgb = match self.space {
            Space::Srgb => components,
            Space::SrgbLinear => components.map(encode_gamma),
            Space::Hsl => hsl_to_srgb(components),
            Space::Hwb => hwb_to_srgb(components),
            Space::Oklab => oklab_to_linear(components).map(encode_gamma),
            Space::Oklch => oklab_to_linear(polar_to_rectangular(components)).map(encode_gamma),
        };
        match target {
            Space::Srgb => srgb,
            Space::SrgbLinear => srgb.map(decode_gamma),
            Space::Hsl => srgb_to_hsl(srgb),
            Space::Hwb => srgb_to_hwb(srgb),
            Space::Oklab => linear_to_oklab(srgb.map(decode_gamma)),
            Space::Oklch => rectangular_to_polar(linear_to_oklab(srgb.map(decode_gamma))),
        }
    }
}

impl From<Color> for SpaceColor {
    fn from(color: Color) -> Self {
        Self {
            space: Space::Srgb,
            components: [color.red, color.green, color.blue].map(|value| Some(value.into())),
            alpha: Some(color.alpha.into()),
        }
    }
}

fn decode_gamma(value: f64) -> f64 {
    let magnitude = value.abs();
    let linear = if magnitude <= 0.04045 {
        magnitude / 12.92
    } else {
        ((magnitude + 0.055) / 1.055).powf(2.4)
    };
    linear.copysign(value)
}

fn encode_gamma(value: f64) -> f64 {
    let magnitude = value.abs();
    let encoded = if magnitude <= 0.0031308 {
        magnitude * 12.92
    } else {
        1.055 * magnitude.powf(1.0 / 2.4) - 0.055
    };
    encoded.copysign(value)
}

fn multiply(matrix: Matrix, vector: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0] * vector[0] + row[1] * vector[1] + row[2] * vector[2])
}

type Matrix = [[f64; 3]; 3];

/// The matrices of CSS Color 4, section 17, "Sample code for Color Conversions".
const LINEAR_SRGB_TO_XYZ: Matrix = [
    [
        506_752.0 / 1_228_815.0,
        87_881.0 / 245_763.0,
        12_673.0 / 70_218.0,
    ],
    [
        87_098.0 / 409_605.0,
        175_762.0 / 245_763.0,
        12_673.0 / 175_545.0,
    ],
    [
        7_918.0 / 409_605.0,
        87_881.0 / 737_289.0,
        1_001_167.0 / 1_053_270.0,
    ],
];
const XYZ_TO_LINEAR_SRGB: Matrix = [
    [12_831.0 / 3_959.0, -329.0 / 214.0, -1_974.0 / 3_959.0],
    [
        -851_781.0 / 878_810.0,
        1_648_619.0 / 878_810.0,
        36_519.0 / 878_810.0,
    ],
    [705.0 / 12_673.0, -2_585.0 / 12_673.0, 705.0 / 667.0],
];
const XYZ_TO_LMS: Matrix = [
    [0.819022437996703, 0.3619062600528904, -0.1288737815209879],
    [0.0329836539323885, 0.9292868615863434, 0.0361446663506424],
    [0.0481771893596242, 0.2642395317527308, 0.6335478284694309],
];
const LMS_TO_XYZ: Matrix = [
    [1.2268798758459243, -0.5578149944602171, 0.2813910456659647],
    [-0.0405757452148008, 1.112286803280317, -0.0717110580655164],
    [-0.0763729366746601, -0.4214933324022432, 1.5869240198367816],
];
const LMS_TO_OKLAB: Matrix = [
    [0.210454268309314, 0.7936177747023054, -0.0040720430116193],
    [1.9779985324311684, -2.42859224204858, 0.450593709617411],
    [0.0259040424655478, 0.7827717124575296, -0.8086757549230774],
];
const OKLAB_TO_LMS: Matrix = [
    [1.0, 0.3963377773761749, 0.2158037573099136],
    [1.0, -0.1055613458156586, -0.0638541728258133],
    [1.0, -0.0894841775298119, -1.2914855480194092],
];

fn linear_to_oklab(linear: [f64; 3]) -> [f64; 3] {
    let cones = multiply(XYZ_TO_LMS, multiply(LINEAR_SRGB_TO_XYZ, linear));
    multiply(LMS_TO_OKLAB, cones.map(f64::cbrt))
}

fn oklab_to_linear(oklab: [f64; 3]) -> [f64; 3] {
    let cones = multiply(OKLAB_TO_LMS, oklab).map(|cone| cone.powi(3));
    multiply(XYZ_TO_LINEAR_SRGB, multiply(LMS_TO_XYZ, cones))
}

fn rectangular_to_polar([lightness, a, b]: [f64; 3]) -> [f64; 3] {
    [
        lightness,
        a.hypot(b),
        b.atan2(a).to_degrees().rem_euclid(360.0),
    ]
}

fn polar_to_rectangular([lightness, chroma, hue]: [f64; 3]) -> [f64; 3] {
    let (sine, cosine) = hue.to_radians().sin_cos();
    [lightness, chroma * cosine, chroma * sine]
}

pub(super) fn hsl_to_srgb([hue, saturation, lightness]: [f64; 3]) -> [f64; 3] {
    let amplitude = saturation * lightness.min(1.0 - lightness);
    [0.0, 8.0, 4.0].map(|offset| {
        let position = (offset + hue / 30.0).rem_euclid(12.0);
        lightness - amplitude * (position - 3.0).min(9.0 - position).clamp(-1.0, 1.0)
    })
}

pub(super) fn srgb_to_hsl(srgb: [f64; 3]) -> [f64; 3] {
    let [red, green, blue] = srgb;
    let maximum = red.max(green).max(blue);
    let minimum = red.min(green).min(blue);
    let lightness = (maximum + minimum) / 2.0;
    let range = maximum - minimum;
    let reach = lightness.min(1.0 - lightness);
    if range == 0.0 || reach == 0.0 {
        return [0.0, 0.0, lightness];
    }
    let sector = if maximum == red {
        (green - blue) / range
    } else if maximum == green {
        (blue - red) / range + 2.0
    } else {
        (red - green) / range + 4.0
    };
    let hue = (sector * 60.0).rem_euclid(360.0);
    let saturation = (maximum - lightness) / reach;
    if saturation < 0.0 {
        return [(hue + 180.0).rem_euclid(360.0), -saturation, lightness];
    }
    [hue, saturation, lightness]
}

fn hwb_to_srgb([hue, whiteness, blackness]: [f64; 3]) -> [f64; 3] {
    let total = whiteness + blackness;
    if total >= 1.0 {
        return [whiteness / total; 3];
    }
    hsl_to_srgb([hue, 1.0, 0.5]).map(|channel| channel * (1.0 - total) + whiteness)
}

fn srgb_to_hwb(srgb: [f64; 3]) -> [f64; 3] {
    let [red, green, blue] = srgb;
    let [hue, ..] = srgb_to_hsl(srgb);
    [
        hue,
        red.min(green).min(blue),
        1.0 - red.max(green).max(blue),
    ]
}
