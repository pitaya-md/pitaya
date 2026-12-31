//! The options that a theme declares for the plugin Style Settings, in comments of its stylesheet.

use css::{Color, ColorScheme, Environment, FromCss};
use markdown::{Frontmatter, Value};

pub(super) const ID: &str = "obsidian-style-settings";
/// The class that the plugin writes the variables under.
pub(super) const CLASS: &str = "css-settings-manager";

const OPENING: &str = "@settings";
/// Of a variable that says nothing about its limits.
const LARGEST_NUMBER: f64 = 100.;

#[derive(Debug)]
pub(super) struct Declared {
    /// Where the plugin keeps what the person chose.
    pub key: String,
    /// The name of a class or of a variable, without its dashes.
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    /// The heading that it stands under, after the one that the heading itself is under.
    pub headings: (String, Option<String>),
    pub kind: Kind,
}

#[derive(Debug)]
pub(super) enum Kind {
    Toggle {
        default: bool,
    },
    /// Puts the chosen class on `body`.
    Classes(Choices),
    /// Gives a variable the chosen value.
    Values(Choices),
    Color {
        light: Option<Color>,
        dark: Option<Color>,
        /// The variables that get the color, with the way each one has it written.
        variables: Vec<(String, ColorFormat)>,
        has_opacity: bool,
    },
    Number {
        default: f64,
        min: f64,
        max: f64,
        step: f64,
        unit: String,
    },
}

#[derive(Debug)]
pub(super) struct Choices {
    pub choices: Vec<Choice>,
    pub default: Option<String>,
    pub is_quoted: bool,
}

#[derive(Debug)]
pub(super) struct Choice {
    pub value: String,
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColorFormat {
    Whole,
    HslValues,
    HslParts,
    HslDecimalParts,
    RgbValues,
    RgbParts,
}

/// The options of a stylesheet, and the keys of others that only the plugin can offer.
pub(super) fn read(source: &str) -> (Vec<Declared>, Vec<String>) {
    let (mut options, mut others) = (Vec::new(), Vec::new());
    for block in blocks(source) {
        read_block(block, &mut options, &mut others);
    }
    (options, others)
}

fn blocks(source: &str) -> impl Iterator<Item = &str> {
    source.split("/*").skip(1).filter_map(|comment| {
        let (comment, _) = comment.split_once("*/")?;
        let comment = comment.strip_prefix('!').unwrap_or(comment);
        let block = comment.trim_start().strip_prefix(OPENING)?;
        block.starts_with(['\r', '\n']).then_some(block)
    })
}

fn read_block(block: &str, options: &mut Vec<Declared>, others: &mut Vec<String>) {
    let block = block.trim_matches(['\r', '\n']).replace('\t', "    ");
    let Some(block) = Frontmatter::read(&format!("---\n{block}\n---\n")) else {
        return;
    };
    if let Err(error) = block.properties() {
        log::warn!("the options of a theme of Obsidian are damaged: {error}");
        return;
    }
    let text = |key| block.get(key).and_then(text);
    let (Some(section), Some(Value::List(entries))) = (text("id"), block.get("settings")) else {
        return;
    };
    let section_name = text("name").unwrap_or_else(|| section.clone());
    let mut headings: Vec<(i64, String)> = Vec::new();
    for entry in entries {
        let Value::Map(fields) = entry else {
            continue;
        };
        let fields = Fields(fields);
        let (Some(id), Some(kind)) = (fields.text("id"), fields.text("type")) else {
            continue;
        };
        let name = fields.text("title").unwrap_or_else(|| id.clone());
        match kind.as_str() {
            "heading" => {
                let level = fields.number("level").unwrap_or(1.) as i64;
                headings.retain(|(other, _)| *other < level);
                headings.push((level, name));
                continue;
            }
            "info-text" => continue,
            _ => {}
        }
        let key = format!("{section}@@{id}");
        let Some(kind) = fields.kind(&kind, &id) else {
            others.push(key);
            continue;
        };
        let headings = match &headings[..] {
            [] => (section_name.clone(), None),
            [(_, only)] => (only.clone(), None),
            [(_, first), .., (_, last)] => (first.clone(), Some(last.clone())),
        };
        options.push(Declared {
            key,
            description: fields.text("description"),
            id,
            name,
            headings,
            kind,
        });
    }
}

struct Fields<'a>(&'a [(String, Value)]);

impl Fields<'_> {
    fn get(&self, key: &str) -> Option<&Value> {
        let field = self.0.iter().find(|(own, _)| own == key);
        field.map(|(_, value)| value)
    }

    fn text(&self, key: &str) -> Option<String> {
        self.get(key).and_then(text)
    }

    fn number(&self, key: &str) -> Option<f64> {
        let number = self.text(key)?.parse::<f64>().ok()?;
        number.is_finite().then_some(number)
    }

    fn is_on(&self, key: &str) -> bool {
        self.get(key) == Some(&Value::Bool(true))
    }

    fn kind(&self, kind: &str, id: &str) -> Option<Kind> {
        let color = |key| self.text(key).and_then(|text| parse_color(&text));
        Some(match kind {
            "class-toggle" => Kind::Toggle {
                default: self.is_on("default"),
            },
            "class-select" => Kind::Classes(self.choices()?),
            "variable-select" => Kind::Values(self.choices()?),
            "variable-color" => Kind::Color {
                light: color("default"),
                dark: color("default"),
                variables: self.color_variables(id)?,
                has_opacity: self.is_on("opacity"),
            },
            "variable-themed-color" => Kind::Color {
                light: color("default-light"),
                dark: color("default-dark"),
                variables: self.color_variables(id)?,
                has_opacity: self.is_on("opacity"),
            },
            "variable-number" | "variable-number-slider" => {
                let default = self.number("default")?;
                let (least, most) = (default.min(0.), LARGEST_NUMBER.max(default * 4.));
                let step = if default.fract() == 0. { 1. } else { 0.1 };
                Kind::Number {
                    default,
                    min: self.number("min").unwrap_or(least).min(default),
                    max: self.number("max").unwrap_or(most).max(default),
                    step: self
                        .number("step")
                        .filter(|step| *step > 0.)
                        .unwrap_or(step),
                    unit: self.text("format").unwrap_or_default(),
                }
            }
            _ => return None,
        })
    }

    fn choices(&self) -> Option<Choices> {
        let Some(Value::List(choices)) = self.get("options") else {
            return None;
        };
        let choices = choices.iter().filter_map(|choice| match choice {
            Value::Map(fields) => {
                let fields = Fields(fields);
                let value = fields.text("value")?;
                let name = fields.text("label").unwrap_or_else(|| value.clone());
                Some(Choice { value, name })
            }
            value => text(value).map(|value| Choice {
                name: value.clone(),
                value,
            }),
        });
        Some(Choices {
            choices: choices.collect(),
            default: self.text("default"),
            is_quoted: self.is_on("quotes"),
        })
    }

    fn color_variables(&self, id: &str) -> Option<Vec<(String, ColorFormat)>> {
        let format = ColorFormat::new(&self.text("format")?)?;
        let mut variables = vec![(id.to_owned(), format)];
        if let Some(Value::List(others)) = self.get("alt-format") {
            variables.extend(others.iter().filter_map(|other| {
                let Value::Map(fields) = other else {
                    return None;
                };
                let fields = Fields(fields);
                let format = ColorFormat::new(&fields.text("format")?)?;
                Some((fields.text("id")?, format))
            }));
        }
        Some(variables)
    }
}

fn text(value: &Value) -> Option<String> {
    let text = match value {
        Value::Null | Value::List(_) | Value::Map(_) => return None,
        value => value.to_text(),
    };
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub(super) fn parse_color(text: &str) -> Option<Color> {
    let environment = Environment {
        viewport_width: 0.,
        viewport_height: 0.,
        color_scheme: ColorScheme::Light,
        font_size: 16.,
    };
    let is_color = ["#", "rgb", "hsl"].iter().any(|own| text.starts_with(own));
    Color::from_css(text, &environment).filter(|_| is_color)
}

impl ColorFormat {
    fn new(name: &str) -> Option<Self> {
        Some(match name {
            "hex" | "rgb" | "hsl" => Self::Whole,
            "hsl-values" => Self::HslValues,
            "hsl-split" => Self::HslParts,
            "hsl-split-decimal" => Self::HslDecimalParts,
            "rgb-values" => Self::RgbValues,
            "rgb-split" => Self::RgbParts,
            _ => return None,
        })
    }

    /// The declarations that the plugin writes for a color.
    pub(super) fn declarations(self, name: &str, color: Color, has_opacity: bool) -> String {
        let [red, green, blue, _] = color.to_rgba8();
        let (hue, saturation, lightness) = hsl(color);
        let alpha = color.alpha;
        let with_alpha = match has_opacity {
            true => format!(",{alpha}"),
            false => String::new(),
        };
        let parts = |parts: [(&str, String); 3]| {
            let parts = parts.map(|(part, value)| format!("--{name}-{part}: {value};"));
            let alpha = has_opacity.then(|| format!("--{name}-a: {alpha};"));
            parts.concat() + &alpha.unwrap_or_default()
        };
        match self {
            Self::Whole => format!("--{name}: {color};"),
            Self::HslValues => {
                format!("--{name}: {hue},{saturation}%,{lightness}%{with_alpha};")
            }
            Self::RgbValues => format!("--{name}: {red},{green},{blue}{with_alpha};"),
            Self::RgbParts => parts([
                ("r", red.to_string()),
                ("g", green.to_string()),
                ("b", blue.to_string()),
            ]),
            Self::HslParts => parts([
                ("h", hue.to_string()),
                ("s", format!("{saturation}%")),
                ("l", format!("{lightness}%")),
            ]),
            Self::HslDecimalParts => parts([
                ("h", hue.to_string()),
                ("s", (saturation / 100.).to_string()),
                ("l", (lightness / 100.).to_string()),
            ]),
        }
    }
}

/// The hue in degrees, and the saturation and the lightness in percent.
fn hsl(color: Color) -> (f32, f32, f32) {
    let Color {
        red, green, blue, ..
    } = color;
    let (most, least) = (red.max(green).max(blue), red.min(green).min(blue));
    let (range, lightness) = (most - least, (most + least) / 2.);
    if range <= f32::EPSILON {
        return (0., 0., lightness * 100.);
    }
    let sector = match most {
        most if most == red => ((green - blue) / range).rem_euclid(6.),
        most if most == green => (blue - red) / range + 2.,
        _ => (red - green) / range + 4.,
    };
    let saturation = range / (1. - (2. * lightness - 1.).abs());
    (sector * 60., saturation * 100., lightness * 100.)
}
