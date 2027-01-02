use std::{fmt, sync::Arc};

use indexmap::IndexMap;
use language::tr;
use markdown::Value;
use rustc_hash::FxBuildHasher;
use url::Url;

use crate::{
    definition::is_timestamp,
    text::{is_script_whitespace, trim},
};

/// How a property is edited, compared and grouped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BaseType {
    Text,
    Number,
    Select,
    Tags,
    Person,
    Date,
    Checkbox,
    Url,
    Email,
    Phone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltInType {
    Text,
    Number,
    Select,
    Tags,
    Person,
    Date,
    Checkbox,
    Url,
    Email,
    Phone,
    CreatedTime,
    CreatedBy,
    LastEditedTime,
    LastEditedBy,
    Id,
}

/// The type of a property, as the schema names it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum PropertyType {
    BuiltIn(BuiltInType),
    /// A type that a plugin registers. It stays in the schema while the plugin is off.
    Custom(Arc<str>),
}

/// What the interface shows about a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TypeInfo<'a> {
    pub base: BaseType,
    pub display_name: &'a str,
    /// The name of a Lucide icon.
    pub icon: &'a str,
    /// Only the app writes the value.
    pub read_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum InvalidValue {
    #[error("{}", tr!("Expected text"))]
    NotText,
    #[error("{}", tr!("Expected a number"))]
    NotNumber,
    #[error("{}", tr!("Expected a list of tags"))]
    NotTags,
    #[error("{}", tr!("Expected true or false"))]
    NotCheckbox,
    #[error("{}", tr!("The value cannot be empty"))]
    Empty,
    #[error("{}", tr!("Expected a date like 2026-10-11"))]
    NotDate,
    #[error("{}", tr!("Expected a time like 2026-10-11T12:00:00Z"))]
    NotTimestamp,
    #[error("{}", tr!("Invalid url"))]
    NotUrl,
    #[error("{}", tr!("Invalid email"))]
    NotEmail,
    #[error("{}", tr!("Invalid phone number"))]
    NotPhone,
    /// The reason that a plugin gives.
    #[error("{0}")]
    Rejected(String),
}

/// The rules that a plugin adds to its base type.
pub trait PropertyCodec: Send + Sync {
    /// Checks a value and turns it into the one that the note stores. It can wait for the plugin,
    /// so it must not run on a thread that draws the interface.
    fn encode(&self, value: Value) -> Result<Value, InvalidValue>;
}

#[derive(Clone)]
pub struct CustomPropertyType {
    pub name: String,
    pub base: BaseType,
    pub display_name: String,
    pub icon: String,
    pub read_only: bool,
    pub codec: Arc<dyn PropertyCodec>,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    #[error("a property type must have a name")]
    MissingName,
    #[error("the built-in property type \"{0}\" cannot be replaced")]
    BuiltIn(String),
    #[error("the property type \"{0}\" is already registered")]
    AlreadyRegistered(String),
}

/// Every type that the vault can use now: the built-in ones and those of the active plugins.
#[derive(Clone, Default)]
pub struct PropertyTypes {
    custom: IndexMap<Arc<str>, CustomPropertyType, FxBuildHasher>,
}

impl BuiltInType {
    pub const ALL: [Self; 15] = [
        Self::Text,
        Self::Number,
        Self::Select,
        Self::Tags,
        Self::Person,
        Self::Date,
        Self::Checkbox,
        Self::Url,
        Self::Email,
        Self::Phone,
        Self::CreatedTime,
        Self::CreatedBy,
        Self::LastEditedTime,
        Self::LastEditedBy,
        Self::Id,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Number => "number",
            Self::Select => "select",
            Self::Tags => "tags",
            Self::Person => "person",
            Self::Date => "date",
            Self::Checkbox => "checkbox",
            Self::Url => "url",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::CreatedTime => "created_time",
            Self::CreatedBy => "created_by",
            Self::LastEditedTime => "last_edited_time",
            Self::LastEditedBy => "last_edited_by",
            Self::Id => "id",
        }
    }

    pub fn info(self) -> TypeInfo<'static> {
        let (base, display_name, icon) = match self {
            Self::Text => (BaseType::Text, tr!("Text"), "type"),
            Self::Number => (BaseType::Number, tr!("Number"), "hash"),
            Self::Select => (BaseType::Select, tr!("Select"), "circle-chevron-down"),
            Self::Tags => (BaseType::Tags, tr!("Tags"), "tags"),
            Self::Person => (BaseType::Person, tr!("Person"), "users"),
            Self::Date => (BaseType::Date, tr!("Date"), "calendar"),
            Self::Checkbox => (BaseType::Checkbox, tr!("Checkbox"), "square-check"),
            Self::Url => (BaseType::Url, tr!("URL"), "link"),
            Self::Email => (BaseType::Email, tr!("Email"), "mail"),
            Self::Phone => (BaseType::Phone, tr!("Phone"), "phone"),
            Self::CreatedTime => (BaseType::Date, tr!("Created time"), "calendar-clock"),
            Self::CreatedBy => (BaseType::Text, tr!("Created by"), "user-round"),
            Self::LastEditedTime => (BaseType::Date, tr!("Last edited time"), "history"),
            Self::LastEditedBy => (BaseType::Text, tr!("Last edited by"), "user-round-pen"),
            Self::Id => (BaseType::Text, tr!("ID"), "fingerprint"),
        };
        let read_only = matches!(
            self,
            Self::CreatedTime
                | Self::CreatedBy
                | Self::LastEditedTime
                | Self::LastEditedBy
                | Self::Id
        );
        TypeInfo {
            base,
            display_name: display_name.as_str(),
            icon,
            read_only,
        }
    }

    pub fn validate(self, value: &Value) -> Result<(), InvalidValue> {
        let text = || match value {
            Value::String(text) => Ok(text.as_str()),
            _ => Err(InvalidValue::NotText),
        };
        let require = |is_valid: bool, error| if is_valid { Ok(()) } else { Err(error) };
        match self {
            Self::Text | Self::Person => text().map(|_| ()),
            Self::Number => {
                let is_number = match value {
                    Value::Integer(_) => true,
                    Value::Float(number) => number.is_finite(),
                    _ => false,
                };
                require(is_number, InvalidValue::NotNumber)
            }
            Self::Tags => {
                let is_tags = matches!(value, Value::List(items)
                    if items.iter().all(|item| matches!(item, Value::String(_))));
                require(is_tags, InvalidValue::NotTags)
            }
            Self::Checkbox => require(matches!(value, Value::Bool(_)), InvalidValue::NotCheckbox),
            Self::Select | Self::CreatedBy | Self::LastEditedBy | Self::Id => {
                require(!text()?.is_empty(), InvalidValue::Empty)
            }
            Self::Date => require(is_date(text()?), InvalidValue::NotDate),
            Self::CreatedTime | Self::LastEditedTime => {
                require(is_timestamp(text()?), InvalidValue::NotTimestamp)
            }
            Self::Url => require(Url::parse(text()?).is_ok(), InvalidValue::NotUrl),
            Self::Email => require(is_email(text()?), InvalidValue::NotEmail),
            Self::Phone => require(is_phone(text()?), InvalidValue::NotPhone),
        }
    }
}

impl PropertyType {
    pub fn parse(name: &str) -> Self {
        BuiltInType::ALL
            .into_iter()
            .find(|built_in| built_in.name() == name)
            .map_or_else(|| Self::Custom(name.into()), Self::BuiltIn)
    }

    pub fn name(&self) -> &str {
        match self {
            Self::BuiltIn(built_in) => built_in.name(),
            Self::Custom(name) => name,
        }
    }
}

impl From<BuiltInType> for PropertyType {
    fn from(built_in: BuiltInType) -> Self {
        Self::BuiltIn(built_in)
    }
}

impl fmt::Display for PropertyType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl PropertyTypes {
    /// Adds the type of a plugin. The name should start with the id of the plugin.
    pub fn register(&mut self, mut custom: CustomPropertyType) -> Result<(), RegisterError> {
        custom.name = trim(&custom.name).to_owned();
        let name = custom.name.as_str();
        if name.is_empty() {
            return Err(RegisterError::MissingName);
        }
        if matches!(PropertyType::parse(name), PropertyType::BuiltIn(_)) {
            return Err(RegisterError::BuiltIn(custom.name));
        }
        if self.custom.contains_key(name) {
            return Err(RegisterError::AlreadyRegistered(custom.name));
        }
        self.custom.insert(name.into(), custom);
        Ok(())
    }

    pub fn unregister(&mut self, name: &str) -> Option<CustomPropertyType> {
        self.custom.shift_remove(name)
    }

    pub fn iter(&self) -> impl Iterator<Item = (PropertyType, TypeInfo<'_>)> {
        let built_in = BuiltInType::ALL
            .into_iter()
            .map(|built_in| (built_in.into(), built_in.info()));
        let custom = self
            .custom
            .iter()
            .map(|(name, custom)| (PropertyType::Custom(name.clone()), custom.info()));
        built_in.chain(custom)
    }

    /// Returns nothing for a type whose plugin is not active.
    pub fn info(&self, kind: &PropertyType) -> Option<TypeInfo<'_>> {
        match kind {
            PropertyType::BuiltIn(built_in) => Some(built_in.info()),
            PropertyType::Custom(name) => self.custom.get(name).map(CustomPropertyType::info),
        }
    }

    pub fn base(&self, kind: &PropertyType) -> Option<BaseType> {
        self.info(kind).map(|info| info.base)
    }

    /// Checks one value. An unknown type accepts none.
    pub(crate) fn encode(
        &self,
        kind: &PropertyType,
        value: Value,
    ) -> Option<Result<Value, InvalidValue>> {
        match kind {
            PropertyType::BuiltIn(built_in) => Some(built_in.validate(&value).map(|()| value)),
            PropertyType::Custom(name) => {
                let codec = &self.custom.get(name)?.codec;
                Some(codec.encode(value))
            }
        }
    }
}

impl fmt::Debug for PropertyTypes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PropertyTypes")
            .field("custom", &self.custom.keys())
            .finish()
    }
}

impl CustomPropertyType {
    fn info(&self) -> TypeInfo<'_> {
        TypeInfo {
            base: self.base,
            display_name: &self.display_name,
            icon: &self.icon,
            read_only: self.read_only,
        }
    }
}

/// `YYYY-MM-DD` in digits. The mobile app accepts days that no month has.
pub(crate) fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            4 | 7 => *byte == b'-',
            _ => byte.is_ascii_digit(),
        })
}

fn is_email(text: &str) -> bool {
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    let is_local = !local.starts_with('.')
        && !local.ends_with(['.', '\''])
        && !local.is_empty()
        && local
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_'+-.".contains(&byte));
    let labels: Vec<_> = domain.split('.').collect();
    let is_domain = labels.split_last().is_some_and(|(last, labels)| {
        last.len() >= 2
            && last.bytes().all(|byte| byte.is_ascii_alphabetic())
            && !labels.is_empty()
            && labels.iter().all(|label| {
                label.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && label
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
    });
    is_local && is_domain && !text.contains("..")
}

fn is_phone(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|first| first == '+' || first.is_ascii_digit())
        && chars.clone().count() >= 2
        && chars.all(|c| {
            c.is_ascii_digit() || is_script_whitespace(c) || matches!(c, '(' | ')' | '.' | '-')
        })
}

/// The type that a value without a definition most likely has.
pub(crate) fn infer(value: &Value) -> BuiltInType {
    let text = match value {
        Value::Bool(_) => return BuiltInType::Checkbox,
        Value::Integer(_) | Value::Float(_) => return BuiltInType::Number,
        Value::String(text) => text.as_str(),
        _ => return BuiltInType::Text,
    };
    let starts_with = |prefix: &str| {
        text.get(..prefix.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    };
    if is_date(text) {
        BuiltInType::Date
    } else if starts_with("http://") || starts_with("https://") {
        BuiltInType::Url
    } else if looks_like_email(text) {
        BuiltInType::Email
    } else {
        BuiltInType::Text
    }
}

fn looks_like_email(text: &str) -> bool {
    let Some((local, domain)) = text.split_once('@') else {
        return false;
    };
    let mut inner_dots = domain
        .char_indices()
        .filter(|(at, c)| *c == '.' && *at > 0 && at + 1 < domain.len());
    !local.is_empty()
        && !domain.contains('@')
        && !text.contains(is_script_whitespace)
        && inner_dots.next().is_some()
}
