use language::tr;
use std::{fmt, sync::Arc};

use jiff::fmt::temporal::DateTimePrinter;
use markdown::{ClockTime, Date};
use rustc_hash::FxHashMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};
use uuid::Uuid;

use crate::{
    BaseType, BuiltInType, Collation, PropertyType, PropertyTypes, VaultSchema,
    text::{slug, trim, unique},
};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum IdError {
    #[error("\"{0}\" is not a UUID")]
    NotUuid(String),
    #[error("{}", tr!("a name cannot be empty"))]
    EmptyLabel,
    #[error("\"{0}\" is not a UTC time")]
    NotTimestamp(String),
}

macro_rules! text_type {
    ($(#[$meta:meta])* $name:ident, $parse:expr) => {
        $(#[$meta])*
        #[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String")]
        pub struct $name(Arc<str>);

        impl $name {
            pub fn parse(text: &str) -> Result<Self, IdError> {
                let parse: fn(&str) -> Result<&str, IdError> = $parse;
                parse(text).map(|text| Self(text.into()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = IdError;

            fn try_from(text: String) -> Result<Self, IdError> {
                Self::parse(&text)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

text_type!(
    /// The stable id of a property. It keeps the spelling of the file.
    PropertyId,
    parse_uuid
);
text_type!(
    /// The stable id of a select option, which is also the value that notes store.
    OptionId,
    parse_uuid
);
text_type!(
    /// A key, a name or an option label. It is never empty and has no blanks around it.
    Label,
    |text| Some(trim(text))
        .filter(|text| !text.is_empty())
        .ok_or(IdError::EmptyLabel)
);
text_type!(
    /// A UTC time such as `2026-10-11T12:00:00.000Z`. It keeps the spelling of the file.
    Timestamp,
    |text| is_timestamp(text)
        .then_some(text)
        .ok_or_else(|| IdError::NotTimestamp(text.to_owned()))
);

fn parse_uuid(text: &str) -> Result<&str, IdError> {
    if text.len() == 36 && Uuid::try_parse(text).is_ok() {
        Ok(text)
    } else {
        Err(IdError::NotUuid(text.to_owned()))
    }
}

pub(crate) fn is_timestamp(text: &str) -> bool {
    let Some((date, time)) = text.strip_suffix('Z').and_then(|text| text.split_once('T')) else {
        return false;
    };
    let number = |text: &str| -> Option<u8> {
        (text.len() == 2 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse().ok())?
    };
    let mut parts = time.splitn(3, ':');
    let hour = parts.next().and_then(number);
    let minute = parts.next().and_then(number);
    let seconds_are_valid = parts.next().is_none_or(|seconds| {
        let (seconds, fraction) = match seconds.split_once('.') {
            Some((seconds, fraction)) => (seconds, Some(fraction)),
            None => (seconds, None),
        };
        number(seconds).is_some_and(|seconds| seconds < 60)
            && fraction.is_none_or(|fraction| {
                !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit())
            })
    });
    Date::parse(date).is_some()
        && hour
            .zip(minute)
            .is_some_and(|(hour, minute)| ClockTime::new(hour, minute).is_some())
        && seconds_are_valid
}

impl From<jiff::Timestamp> for Timestamp {
    fn from(timestamp: jiff::Timestamp) -> Self {
        let printer = DateTimePrinter::new().precision(Some(3));
        Self(printer.timestamp_to_string(&timestamp).into())
    }
}

macro_rules! id_from_uuid {
    ($($name:ident),*) => {$(
        impl From<Uuid> for $name {
            fn from(id: Uuid) -> Self {
                Self(id.to_string().into())
            }
        }
    )*};
}

id_from_uuid!(PropertyId, OptionId);

/// The color of an option: a name, which each theme draws in its own way, or one that the person
/// chose, which stays as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Color {
    Blue,
    Green,
    Red,
    Amber,
    Gray,
    Purple,
    Pink,
    Teal,
    /// In sRGB.
    Custom([u8; 3]),
}

#[derive(Debug, thiserror::Error)]
#[error(
    "{}",
    tr!("\"{color}\" is neither the name of a color nor a code such as #0a84ff", color = .0)
)]
pub struct ColorError(String);

impl Color {
    pub const NAMED: [Self; 8] = [
        Self::Blue,
        Self::Green,
        Self::Red,
        Self::Amber,
        Self::Gray,
        Self::Purple,
        Self::Pink,
        Self::Teal,
    ];

    /// A color that the same name always has.
    pub fn for_name(name: &str) -> Self {
        const TINTS: [Color; 4] = [Color::Pink, Color::Amber, Color::Purple, Color::Green];
        let sum = name.bytes().fold(0usize, |sum, byte| {
            sum.wrapping_mul(31).wrapping_add(usize::from(byte))
        });
        TINTS[sum % TINTS.len()]
    }

    /// Reads a name or a code such as `#0a84ff`.
    pub fn parse(text: &str) -> Result<Self, ColorError> {
        let mut named = Self::NAMED.into_iter();
        named
            .find(|color| color.to_string() == text)
            .or_else(|| Self::read_code(text))
            .ok_or_else(|| ColorError(text.to_owned()))
    }

    fn read_code(text: &str) -> Option<Self> {
        let code = text.strip_prefix('#')?;
        let is_code = code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_hexdigit());
        let code = u32::from_str_radix(code, 16).ok().filter(|_| is_code)?;
        let [_, red, green, blue] = code.to_be_bytes();
        Some(Self::Custom([red, green, blue]))
    }
}

/// Writes what [`Color::parse`] reads.
impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Blue => "blue",
            Self::Green => "green",
            Self::Red => "red",
            Self::Amber => "amber",
            Self::Gray => "gray",
            Self::Purple => "purple",
            Self::Pink => "pink",
            Self::Teal => "teal",
            Self::Custom([red, green, blue]) => {
                return write!(formatter, "#{red:02x}{green:02x}{blue:02x}");
            }
        })
    }
}

impl TryFrom<String> for Color {
    type Error = ColorError;

    fn try_from(text: String) -> Result<Self, ColorError> {
        Self::parse(&text)
    }
}

impl From<Color> for String {
    fn from(color: Color) -> Self {
        color.to_string()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OptionSort {
    #[default]
    Manual,
    Alphabetical,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PropertyOption {
    pub id: OptionId,
    pub label: Label,
    pub color: Color,
    /// Fields of a newer version of the app.
    #[serde(flatten)]
    pub other: Map<String, Json>,
}

/// A property that the vault knows. [`VaultSchema`] checks the rules between its fields.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PropertyDefinition {
    pub id: PropertyId,
    /// The key in the frontmatter. It never changes.
    pub key: Label,
    pub name: Label,
    #[serde(rename = "type")]
    pub kind: PropertyType,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Vec<PropertyOption>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_option_id: Option<OptionId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_sort: Option<OptionSort>,
    /// Lets a select or person property hold a list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_when_empty: Option<bool>,
    /// Fields of a newer version of the app.
    #[serde(flatten)]
    pub other: Map<String, Json>,
}

impl Serialize for PropertyType {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for PropertyType {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = Label::deserialize(deserializer)?;
        Ok(Self::parse(name.as_str()))
    }
}

/// Gives new definitions their ids and their creation time.
pub struct Factory<'a> {
    pub new_id: &'a mut dyn FnMut() -> Uuid,
    pub now: Timestamp,
}

/// What a person chooses for a new property.
#[derive(Clone, Debug)]
pub struct NewProperty {
    pub name: Label,
    pub kind: PropertyType,
    /// Made from the name when it is absent.
    pub key: Option<Label>,
}

impl PropertyDefinition {
    pub fn new(
        property: NewProperty,
        schema: &VaultSchema,
        types: &PropertyTypes,
        factory: &mut Factory<'_>,
    ) -> Self {
        let NewProperty { name, kind, key } = property;
        let key = key.unwrap_or_else(|| new_key(&name, schema));
        let kind = if key.as_str() == "author" {
            BuiltInType::Text.into()
        } else {
            kind
        };
        let is_select = types.base(&kind) == Some(BaseType::Select);
        Self {
            id: (factory.new_id)().into(),
            key,
            name,
            kind,
            created_at: factory.now.clone(),
            options: is_select.then(Vec::new),
            default_option_id: None,
            option_sort: is_select.then_some(OptionSort::Manual),
            multiple: None,
            hide_when_empty: None,
            other: Map::new(),
        }
    }

    /// Copies the definition under a free name and key, with new ids for its options.
    pub fn duplicate(&self, schema: &VaultSchema, factory: &mut Factory<'_>) -> Self {
        let is_taken = |name: &str| {
            let name = name.to_lowercase();
            schema
                .properties()
                .iter()
                .any(|property| property.name.as_str().to_lowercase() == name)
        };
        let name = Label(unique(format!("{} copy", self.name), ' ', is_taken).into());
        let mut copy = self.clone();
        let mut new_ids = FxHashMap::default();
        for option in copy.options.iter_mut().flatten() {
            let id = OptionId::from((factory.new_id)());
            new_ids.insert(std::mem::replace(&mut option.id, id.clone()), id);
        }
        copy.default_option_id = self
            .default_option_id
            .as_ref()
            .and_then(|id| new_ids.remove(id));
        copy.id = (factory.new_id)().into();
        copy.key = new_key(&name, schema);
        copy.name = name;
        copy.created_at = factory.now.clone();
        copy
    }

    pub fn options(&self) -> &[PropertyOption] {
        self.options.as_deref().unwrap_or_default()
    }

    pub fn option(&self, id: &str) -> Option<&PropertyOption> {
        self.options()
            .iter()
            .find(|option| option.id.as_str() == id)
    }

    /// The options in the order in which menus and groups show them.
    pub fn sorted_options(&self, collation: &Collation) -> Vec<&PropertyOption> {
        let mut options: Vec<_> = self.options().iter().collect();
        if self.option_sort == Some(OptionSort::Alphabetical) {
            options.sort_by(|left, right| {
                collation.compare(left.label.as_str(), right.label.as_str())
            });
        }
        options
    }

    /// Adds an option. Without a color it takes the next one of the palette.
    pub fn add_option(
        &mut self,
        label: Label,
        color: Option<Color>,
        factory: &mut Factory<'_>,
    ) -> OptionId {
        let options = self.options.get_or_insert_default();
        let id = OptionId::from((factory.new_id)());
        options.push(PropertyOption {
            id: id.clone(),
            label,
            color: color.unwrap_or(Color::NAMED[options.len() % Color::NAMED.len()]),
            other: Map::new(),
        });
        id
    }

    /// Removes an option, also as the default. Notes keep its id as their value.
    pub fn remove_option(&mut self, id: &OptionId) {
        if let Some(options) = &mut self.options {
            options.retain(|option| option.id != *id);
        }
        self.default_option_id = self
            .default_option_id
            .take()
            .filter(|default| default != id);
    }

    /// Changes the type. The options stay only between types that use them.
    pub fn change_kind(&mut self, kind: PropertyType, types: &PropertyTypes) {
        let is_select = |kind: &PropertyType| types.base(kind) == Some(BaseType::Select);
        if is_select(&kind) {
            if !is_select(&self.kind) {
                self.options = Some(Vec::new());
                self.default_option_id = None;
            }
            self.option_sort.get_or_insert_default();
        } else {
            self.options = None;
            self.default_option_id = None;
            self.option_sort = None;
        }
        self.kind = kind;
    }

    /// Tells whether the property stores a list.
    pub fn holds_many(&self, types: &PropertyTypes) -> bool {
        self.multiple == Some(true)
            && matches!(
                types.base(&self.kind),
                Some(BaseType::Select | BaseType::Person)
            )
    }
}

fn new_key(name: &Label, schema: &VaultSchema) -> Label {
    let base = Some(slug(name.as_str()))
        .filter(|slug| !slug.is_empty())
        .unwrap_or_else(|| "property".to_owned());
    let is_taken = |key: &str| {
        schema
            .properties()
            .iter()
            .any(|property| property.key.as_str().to_lowercase() == key)
    };
    Label(unique(base, '-', is_taken).into())
}
