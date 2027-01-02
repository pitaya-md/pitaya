use language::tr;
use std::collections::HashSet;
use std::fmt::Write;
use std::sync::Arc;

use css::{Color, ColorScheme, Environment, FromCss};
use serde_json::{Map, Value};
use thiserror::Error;

use crate::scheme_name;

const PREFIX: &str = "option-";
/// How many options of a theme are read.
pub const MOST_OPTIONS: usize = 500;

/// What a person chose for the options of one theme, by the id of the option. A choice that the
/// theme does not understand has no effect.
pub type OptionChoices = Map<String, Value>;

/// Something that a theme lets the person choose.
#[derive(Clone, Debug, PartialEq)]
pub struct ThemeOption {
    pub id: OptionName,
    pub name: Arc<str>,
    pub description: Option<Arc<str>>,
    pub group: Option<Arc<str>>,
    pub kind: OptionKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum OptionKind {
    Toggle {
        default: bool,
    },
    Select {
        choices: Vec<OptionChoice>,
        default: OptionName,
    },
    Color {
        light: Color,
        dark: Color,
    },
    Number(NumberOption),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionChoice {
    pub value: OptionName,
    pub name: Arc<str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberOption {
    pub default: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub unit: Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    None,
    Pixels,
    Em,
    Rem,
    Percent,
}

/// Lowercase letters, digits and hyphens, because it becomes part of a class or a variable.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OptionName(Arc<str>);

/// What an option is set to in one variant of the theme.
#[derive(Clone, Debug, PartialEq)]
pub enum OptionValue {
    Toggle(bool),
    Select(OptionName),
    Color(Color),
    Number(f64),
}

/// Why an option of a manifest is left out. The theme works without it.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum OptionIssue {
    #[error("{}", tr!("`options` must be a list"))]
    NotAList,
    #[error("{}", tr!("a theme can have at most {MOST_OPTIONS} options"))]
    TooMany,
    #[error("{}", tr!("option {number} must be an object", number = .0))]
    NotAnObject(usize),
    #[error("{}", tr!("option {number} needs an `id` with only lowercase letters, digits and \
                       hyphens", number = .0))]
    InvalidId(usize),
    #[error("{}", tr!("option `{id}` needs a valid `{field}`"))]
    InvalidField { id: Arc<str>, field: &'static str },
    #[error("{}", tr!("option `{id}` repeats an id", id = .0))]
    RepeatedId(Arc<str>),
    #[error("{}", tr!("option `{id}` makes the class `{class}`, which another option makes too"))]
    RepeatedClass { id: Arc<str>, class: String },
}

impl OptionName {
    pub fn new(name: &str) -> Option<Self> {
        let is_word = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let starts_well = name.bytes().next().is_some_and(is_word);
        (starts_well && name.bytes().all(|byte| is_word(byte) || byte == b'-'))
            .then(|| Self(name.into()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Unit {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "",
            Self::Pixels => "px",
            Self::Em => "em",
            Self::Rem => "rem",
            Self::Percent => "%",
        }
    }

    pub fn new(unit: &str) -> Option<Self> {
        [Self::None, Self::Pixels, Self::Em, Self::Rem, Self::Percent]
            .into_iter()
            .find(|known| known.as_str() == unit)
    }
}

impl ThemeOption {
    pub fn default_value(&self, scheme: ColorScheme) -> OptionValue {
        match &self.kind {
            OptionKind::Toggle { default } => OptionValue::Toggle(*default),
            OptionKind::Select { default, .. } => OptionValue::Select(default.clone()),
            OptionKind::Color { light, dark } => OptionValue::Color(match scheme {
                ColorScheme::Light => *light,
                ColorScheme::Dark => *dark,
            }),
            OptionKind::Number(number) => OptionValue::Number(number.default),
        }
    }

    pub fn value(&self, choices: &OptionChoices, scheme: ColorScheme) -> OptionValue {
        let choice = choices.get(self.id.as_str());
        choice
            .and_then(|choice| self.read(choice, scheme))
            .unwrap_or_else(|| self.default_value(scheme))
    }

    fn read(&self, choice: &Value, scheme: ColorScheme) -> Option<OptionValue> {
        Some(match &self.kind {
            OptionKind::Toggle { .. } => OptionValue::Toggle(choice.as_bool()?),
            OptionKind::Select { choices, .. } => {
                let value = choice.as_str()?;
                let known = choices.iter().find(|known| known.value.as_str() == value)?;
                OptionValue::Select(known.value.clone())
            }
            OptionKind::Color { .. } => {
                OptionValue::Color(read_color(choice.get(scheme_name(scheme))?)?)
            }
            OptionKind::Number(number) => {
                let value = choice.as_f64()?;
                let is_inside = (number.min..=number.max).contains(&value);
                OptionValue::Number(is_inside.then_some(value)?)
            }
        })
    }

    /// Writes a choice, or removes it when it is what the theme does by itself. A color is the
    /// one of a single variant.
    pub fn choose(&self, value: &OptionValue, scheme: ColorScheme, choices: &mut OptionChoices) {
        let id = self.id.as_str();
        let is_default = *value == self.default_value(scheme);
        if let OptionValue::Color(color) = value {
            let mut colors = match choices.remove(id) {
                Some(Value::Object(colors)) => colors,
                _ => Map::new(),
            };
            colors.remove(scheme_name(scheme));
            if !is_default {
                colors.insert(scheme_name(scheme).into(), color.to_string().into());
            }
            if !colors.is_empty() {
                choices.insert(id.into(), colors.into());
            }
            return;
        }
        let stored = match value {
            _ if is_default => {
                choices.remove(id);
                return;
            }
            OptionValue::Toggle(is_on) => (*is_on).into(),
            OptionValue::Select(value) => value.as_str().into(),
            OptionValue::Color(color) => color.to_string().into(),
            OptionValue::Number(number) => (*number).into(),
        };
        choices.insert(id.into(), stored);
    }

    /// Every class that the option can put on `body`.
    pub(crate) fn classes(&self) -> impl Iterator<Item = String> + '_ {
        let (own, choices) = match &self.kind {
            OptionKind::Select { choices, .. } => (None, &choices[..]),
            _ => (Some(self.class()), &[][..]),
        };
        let choices = choices.iter().map(|choice| self.class_of(&choice.value));
        own.into_iter().chain(choices)
    }

    fn class(&self) -> String {
        format!("{PREFIX}{}", self.id.as_str())
    }

    fn class_of(&self, value: &OptionName) -> String {
        format!("{}-{}", self.class(), value.as_str())
    }
}

/// What the options of a theme put on `body`, with what the person chose for them.
#[derive(Default)]
pub struct OptionStyles {
    pub classes: Vec<String>,
    pub(crate) variables: String,
}

impl OptionStyles {
    pub fn new(options: &[ThemeOption], choices: &OptionChoices, scheme: ColorScheme) -> Self {
        let mut styles = Self::default();
        for option in options {
            let variable = format!("--{}", option.class());
            let value = option.value(choices, scheme);
            let is_measure = matches!(value, OptionValue::Color(_) | OptionValue::Number(_));
            if is_measure && value != option.default_value(scheme) {
                styles.classes.push(option.class());
            }
            // Writing to a `String` cannot fail.
            match (value, &option.kind) {
                (OptionValue::Toggle(true), _) => styles.classes.push(option.class()),
                (OptionValue::Toggle(false), _) => {}
                (OptionValue::Select(value), _) => styles.classes.push(option.class_of(&value)),
                (OptionValue::Color(color), _) => {
                    writeln!(styles.variables, "{variable}: {color};").ok();
                }
                (OptionValue::Number(value), kind) => {
                    let unit = match kind {
                        OptionKind::Number(number) => number.unit.as_str(),
                        _ => "",
                    };
                    writeln!(styles.variables, "{variable}: {value}{unit};").ok();
                }
            }
        }
        styles
    }

    /// The variables as CSS, which the stylesheet of the theme comes after.
    pub fn stylesheet(&self) -> Option<String> {
        let variables = &self.variables;
        (!variables.is_empty()).then(|| format!("@layer base {{ body {{ {variables} }} }}"))
    }
}

/// Reads the options that are valid, and says why each of the others is left out.
pub(crate) fn read_options(value: Option<&Value>) -> (Vec<ThemeOption>, Vec<OptionIssue>) {
    let mut issues = Vec::new();
    let entries = match value {
        None => return (Vec::new(), issues),
        Some(Value::Array(entries)) => entries,
        Some(_) => return (Vec::new(), vec![OptionIssue::NotAList]),
    };
    if entries.len() > MOST_OPTIONS {
        issues.push(OptionIssue::TooMany);
    }
    let mut options = Vec::new();
    let mut ids = HashSet::new();
    let mut classes = HashSet::new();
    for (index, entry) in entries.iter().take(MOST_OPTIONS).enumerate() {
        let option = read_option(index + 1, entry).and_then(|option| {
            let id = option.id.0.clone();
            if !ids.insert(id.clone()) {
                return Err(OptionIssue::RepeatedId(id));
            }
            let own: Vec<_> = option.classes().collect();
            if let Some(class) = own.iter().find(|class| classes.contains(*class)) {
                let class = class.clone();
                return Err(OptionIssue::RepeatedClass { id, class });
            }
            classes.extend(own);
            Ok(option)
        });
        match option {
            Ok(option) => options.push(option),
            Err(issue) => issues.push(issue),
        }
    }
    (options, issues)
}

fn read_option(position: usize, entry: &Value) -> Result<ThemeOption, OptionIssue> {
    let fields = entry
        .as_object()
        .ok_or(OptionIssue::NotAnObject(position))?;
    let id = fields.get("id").and_then(Value::as_str);
    let id = id
        .and_then(OptionName::new)
        .ok_or(OptionIssue::InvalidId(position))?;
    let invalid = |field| OptionIssue::InvalidField {
        id: id.0.clone(),
        field,
    };
    let optional = |field: &'static str| match fields.get(field) {
        None => Ok(None),
        Some(value) => text(value).map(Some).ok_or_else(|| invalid(field)),
    };
    let name = fields
        .get("name")
        .and_then(text)
        .ok_or_else(|| invalid("name"))?;
    let description = optional("description")?;
    let group = optional("group")?;
    let kind = match fields.get("type").and_then(Value::as_str) {
        Some("toggle") => read_toggle(fields),
        Some("select") => read_select(fields),
        Some("color") => read_colors(fields),
        Some("number") => read_number(fields),
        _ => Err("type"),
    };
    let kind = kind.map_err(invalid)?;
    Ok(ThemeOption {
        id,
        name,
        description,
        group,
        kind,
    })
}

fn text(value: &Value) -> Option<Arc<str>> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.into())
}

fn read_toggle(fields: &Map<String, Value>) -> Result<OptionKind, &'static str> {
    let default = match fields.get("default") {
        None => false,
        Some(default) => default.as_bool().ok_or("default")?,
    };
    Ok(OptionKind::Toggle { default })
}

fn read_select(fields: &Map<String, Value>) -> Result<OptionKind, &'static str> {
    let entries = fields.get("choices").and_then(Value::as_array);
    let entries = entries.filter(|entries| !entries.is_empty());
    let choices: Option<Vec<_>> = entries.ok_or("choices")?.iter().map(read_choice).collect();
    let choices = choices.ok_or("choices")?;
    let mut values = HashSet::new();
    if !choices.iter().all(|choice| values.insert(&choice.value)) {
        return Err("choices");
    }
    let default = fields.get("default").and_then(Value::as_str);
    let default = default.and_then(OptionName::new);
    let default = default.filter(|default| values.contains(default));
    let default = default.ok_or("default")?;
    Ok(OptionKind::Select { choices, default })
}

fn read_choice(entry: &Value) -> Option<OptionChoice> {
    Some(OptionChoice {
        value: OptionName::new(entry.get("value")?.as_str()?)?,
        name: text(entry.get("name")?)?,
    })
}

fn read_colors(fields: &Map<String, Value>) -> Result<OptionKind, &'static str> {
    let default = fields.get("default").ok_or("default")?;
    let color = |scheme| {
        let color = match default {
            Value::Object(colors) => colors.get(scheme_name(scheme)),
            color => Some(color),
        };
        color.and_then(read_color).ok_or("default")
    };
    Ok(OptionKind::Color {
        light: color(ColorScheme::Light)?,
        dark: color(ColorScheme::Dark)?,
    })
}

fn read_number(fields: &Map<String, Value>) -> Result<OptionKind, &'static str> {
    let number = |field| fields.get(field).and_then(Value::as_f64).ok_or(field);
    let (min, max, default) = (number("min")?, number("max")?, number("default")?);
    if min >= max {
        return Err("max");
    }
    if !(min..=max).contains(&default) {
        return Err("default");
    }
    let step = match fields.get("step") {
        None => 1.,
        Some(step) => step.as_f64().filter(|step| *step > 0.).ok_or("step")?,
    };
    let unit = match fields.get("unit") {
        None => Unit::None,
        Some(unit) => unit.as_str().and_then(Unit::new).ok_or("unit")?,
    };
    Ok(OptionKind::Number(NumberOption {
        default,
        min,
        max,
        step,
        unit,
    }))
}

fn read_color(value: &Value) -> Option<Color> {
    parse_option_color(value.as_str()?)
}

/// A color that an option can have, as the app writes it.
pub fn parse_option_color(text: &str) -> Option<Color> {
    let environment = Environment {
        viewport_width: 0.,
        viewport_height: 0.,
        color_scheme: ColorScheme::Light,
        font_size: 16.,
    };
    let color = Color::from_css(text, &environment)?;
    // The rounded form is the one that a file keeps, so both compare as the same color.
    Color::from_css(&color.to_string(), &environment)
}
