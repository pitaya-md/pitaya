use css::Color;
use serde_json::{Map, Value, json};
use theme::Theme;

/// What comes after the accent of the theme, in parts of the color wheel.
const TURNS: [f32; 8] = [0., 0.11, 0.86, 0.44, 0.78, 0.28, 0.94, 0.61];

/// The colors and the font of a diagram, as CSS writes them.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub is_dark: bool,
    pub background: String,
    pub surface: String,
    pub border: String,
    pub text: String,
    pub muted: String,
    pub error: String,
    /// Colors that tell things apart and that the text can be read on.
    pub fills: Vec<String>,
    /// The same colors, strong enough for lines and bars.
    pub strong: Vec<String>,
    pub font_family: String,
}

impl Look {
    /// Each color of the theme as it shows over `background`, which no other one goes through. The
    /// fonts are known by name to all that draw SVG, so that words keep the width they are measured in.
    pub fn of(theme: &Theme, background: Color) -> Self {
        let semantic = &theme.tokens.semantic;
        let over = |color| over(background, color).to_string();
        let [fills, strong] = Self::series(hue(semantic.accent.default), theme.is_dark);
        Self {
            is_dark: theme.is_dark,
            background: over(background),
            surface: over(semantic.bg.secondary),
            border: over(semantic.border.default),
            text: over(semantic.text.primary),
            muted: over(semantic.text.muted),
            error: over(theme.tokens.status.error),
            fills,
            strong,
            font_family: "Helvetica, Arial, sans-serif".to_owned(),
        }
    }

    /// The [`fills`](Self::fills) and the [`strong`](Self::strong) colors that go with an accent.
    /// Its hue is in parts of the color wheel.
    pub fn series(accent: f32, is_dark: bool) -> [Vec<String>; 2] {
        let looks = match is_dark {
            true => [(0.35, 0.28), (0.6, 0.66)],
            false => [(0.7, 0.9), (0.6, 0.52)],
        };
        looks.map(|(saturation, lightness)| {
            let hues = TURNS.iter().map(|turn| (accent + turn).fract());
            hues.map(|hue| hex(hue, saturation, lightness)).collect()
        })
    }

    pub(crate) fn config(&self) -> Value {
        json!({
            "theme": "base",
            "securityLevel": "strict",
            // A diagram may ask for `elk`, which is not in the app. It gets the usual layout.
            "secure": ["layout"],
            "htmlLabels": false,
            "fontFamily": self.font_family,
            "themeVariables": self.variables(),
        })
    }

    fn variables(&self) -> Map<String, Value> {
        let mut variables = Map::new();
        let same = [
            (
                &self.background,
                &[
                    "background",
                    "secondBkg",
                    "secondaryColor",
                    "clusterBkg",
                    "edgeLabelBackground",
                    "labelBoxBkgColor",
                    "altSectionBkgColor",
                    "quadrant2Fill",
                    "quadrant4Fill",
                    "pieStrokeColor",
                ][..],
            ),
            (
                &self.surface,
                &[
                    "mainBkg",
                    "primaryColor",
                    "tertiaryColor",
                    "actorBkg",
                    "activationBkgColor",
                    "sectionBkgColor",
                    "sectionBkgColor2",
                    "quadrant1Fill",
                    "quadrant3Fill",
                    "commitLabelBackground",
                    "tagLabelBackground",
                    "attributeBackgroundColorEven",
                    "attributeBackgroundColorOdd",
                ],
            ),
            (
                &self.border,
                &[
                    "primaryBorderColor",
                    "nodeBorder",
                    "clusterBorder",
                    "actorBorder",
                    "labelBoxBorderColor",
                    "activationBorderColor",
                    "gridColor",
                    "tagLabelBorder",
                    "quadrantInternalBorderStrokeFill",
                    "quadrantExternalBorderStrokeFill",
                    "pieOuterStrokeColor",
                ],
            ),
            (
                &self.text,
                &[
                    "primaryTextColor",
                    "secondaryTextColor",
                    "tertiaryTextColor",
                    "textColor",
                    "titleColor",
                    "nodeTextColor",
                    "noteTextColor",
                    "actorTextColor",
                    "labelTextColor",
                    "loopTextColor",
                    "signalTextColor",
                    "classText",
                    "taskTextColor",
                    "taskTextDarkColor",
                    "taskTextLightColor",
                    "taskTextOutsideColor",
                    "commitLabelColor",
                    "tagLabelColor",
                    "quadrant1TextFill",
                    "quadrant2TextFill",
                    "quadrant3TextFill",
                    "quadrant4TextFill",
                    "quadrantPointTextFill",
                    "quadrantXAxisTextFill",
                    "quadrantYAxisTextFill",
                    "quadrantTitleFill",
                    "pieTitleTextColor",
                    "pieSectionTextColor",
                    "pieLegendTextColor",
                ],
            ),
            (
                &self.muted,
                &[
                    "lineColor",
                    "defaultLinkColor",
                    "signalColor",
                    "archEdgeColor",
                    "archEdgeArrowColor",
                    "archGroupBorderColor",
                    "actorLineColor",
                    "transitionColor",
                    "doneTaskBorderColor",
                ],
            ),
            (
                &self.error,
                &["critBorderColor", "todayLineColor", "errorTextColor"],
            ),
        ];
        for (color, names) in same {
            for name in names {
                variables.insert((*name).to_owned(), json!(color));
            }
        }
        let mut series = |colors: &[String], names: &[(&str, usize)], count: usize| {
            for (index, color) in colors.iter().cycle().take(count).enumerate() {
                for (name, first) in names {
                    variables.insert(format!("{name}{}", index + first), json!(color));
                }
            }
        };
        series(
            &self.fills,
            &[("cScale", 0), ("pie", 1), ("fillType", 0)],
            12,
        );
        series(&self.strong, &[("cScalePeer", 0), ("cScaleInv", 0)], 12);
        series(&self.strong, &[("git", 0)], 8);
        series(
            std::slice::from_ref(&self.background),
            &[("gitInv", 0), ("gitBranchLabel", 0)],
            8,
        );
        series(std::slice::from_ref(&self.text), &[("cScaleLabel", 0)], 12);
        let mut one = |name: &str, color: Option<&String>| {
            if let Some(color) = color {
                variables.insert(name.to_owned(), json!(color));
            }
        };
        one("noteBkgColor", self.fills.first());
        one("noteBorderColor", self.strong.first());
        one("taskBkgColor", self.fills.first());
        one("taskBorderColor", self.strong.first());
        one("activeTaskBkgColor", self.fills.get(1));
        one("activeTaskBorderColor", self.strong.get(1));
        one("doneTaskBkgColor", Some(&self.surface));
        one("critBkgColor", Some(&self.surface));
        one("quadrantPointFill", self.strong.first());
        variables.insert("darkMode".into(), json!(self.is_dark));
        variables.insert("fontFamily".into(), json!(self.font_family));
        variables.insert("pieOpacity".into(), json!("1"));
        variables.insert(
            "xyChart".into(),
            json!({
                "backgroundColor": self.background,
                "titleColor": self.text,
                "xAxisLabelColor": self.text,
                "xAxisTitleColor": self.text,
                "xAxisTickColor": self.muted,
                "xAxisLineColor": self.muted,
                "yAxisLabelColor": self.text,
                "yAxisTitleColor": self.text,
                "yAxisTickColor": self.muted,
                "yAxisLineColor": self.muted,
                "plotColorPalette": self.strong.join(","),
            }),
        );
        variables
    }
}

fn hex(hue: f32, saturation: f32, lightness: f32) -> String {
    let reach = saturation * lightness.min(1. - lightness);
    let [red, green, blue] = [0., 8., 4.].map(|offset| {
        let turn = (offset + hue * 12.) % 12.;
        let part = lightness - reach * (turn - 3.).min(9. - turn).clamp(-1., 1.);
        (part * 255.).round() as u8
    });
    format!("#{red:02x}{green:02x}{blue:02x}")
}

fn over(background: Color, color: Color) -> Color {
    let part = |behind: f32, part: f32| part * color.alpha + behind * (1. - color.alpha);
    Color {
        red: part(background.red, color.red),
        green: part(background.green, color.green),
        blue: part(background.blue, color.blue),
        alpha: 1.,
    }
}

/// In parts of the color wheel.
fn hue(color: Color) -> f32 {
    let Color {
        red, green, blue, ..
    } = color;
    let most = red.max(green).max(blue);
    let range = most - red.min(green).min(blue);
    if range == 0. {
        return 0.;
    }
    let turn = if most == red {
        (green - blue) / range
    } else if most == green {
        (blue - red) / range + 2.
    } else {
        (red - green) / range + 4.
    };
    (turn / 6.).rem_euclid(1.)
}
