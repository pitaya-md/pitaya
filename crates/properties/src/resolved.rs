use std::sync::Arc;

use markdown::Value;

use crate::{
    BaseType, BuiltInType, PropertyDefinition, PropertyMap, PropertyType, PropertyTypes, TypeInfo,
    VaultSchema, kind::infer,
};

pub(crate) const TAGS_KEY: &str = "tags";
const ALIASES_KEY: &str = "aliases";
pub(crate) const DATABASE_KEY: &str = "database";

/// A property that a note or a database shows.
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedProperty {
    Defined(Arc<PropertyDefinition>),
    /// The `tags` list of a vault whose schema does not define it.
    Tags,
    /// A key that notes use and the schema does not define.
    Observed {
        key: String,
        /// The key with spaces and capitals.
        name: String,
        kind: BuiltInType,
    },
    /// A key with several values that the schema does not define. No type of the schema holds any
    /// list, so it has none.
    List {
        key: String,
        /// The key with spaces and capitals.
        name: String,
    },
}

impl ResolvedProperty {
    pub(crate) fn observe(key: &str, sample: Option<&Value>) -> Self {
        Self::Observed {
            key: key.to_owned(),
            name: title_case(key),
            kind: sample.map_or(BuiltInType::Text, infer),
        }
    }

    /// A key whose sample value is a list.
    pub(crate) fn observe_list(key: &str) -> Self {
        Self::List {
            key: key.to_owned(),
            name: title_case(key),
        }
    }

    pub fn key(&self) -> &str {
        match self {
            Self::Defined(definition) => definition.key.as_str(),
            Self::Tags => TAGS_KEY,
            Self::Observed { key, .. } | Self::List { key, .. } => key,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Self::Defined(definition) => definition.name.as_str(),
            Self::Tags => TAGS_KEY,
            Self::Observed { name, .. } | Self::List { name, .. } => name,
        }
    }

    pub fn kind(&self) -> PropertyType {
        match self {
            Self::Defined(definition) => definition.kind.clone(),
            Self::Tags | Self::List { .. } => BuiltInType::Tags.into(),
            Self::Observed { kind, .. } => (*kind).into(),
        }
    }

    pub fn definition(&self) -> Option<&Arc<PropertyDefinition>> {
        match self {
            Self::Defined(definition) => Some(definition),
            Self::Tags | Self::Observed { .. } | Self::List { .. } => None,
        }
    }

    /// Returns nothing for a type whose plugin is not active.
    pub fn info<'a>(&self, types: &'a PropertyTypes) -> Option<TypeInfo<'a>> {
        match self {
            Self::Defined(definition) => types.info(&definition.kind),
            Self::Tags | Self::List { .. } => Some(BuiltInType::Tags.info()),
            Self::Observed { kind, .. } => Some(kind.info()),
        }
    }

    /// The base type. A type that is not available reads as text.
    pub fn base(&self, types: &PropertyTypes) -> BaseType {
        self.info(types).map_or(BaseType::Text, |info| info.base)
    }
}

/// Tells whether a key without a definition stays out of the property rows.
pub(crate) fn is_internal(key: &str) -> bool {
    matches!(
        key.to_lowercase().as_str(),
        TAGS_KEY | ALIASES_KEY | "pitaya-tags" | DATABASE_KEY
    )
}

pub(crate) fn is_scalar(value: &Value) -> bool {
    !matches!(value, Value::List(_) | Value::Map(_))
}

/// The properties of a note that hold several values and that the schema does not define.
pub fn observe_lists(properties: &PropertyMap, schema: &VaultSchema) -> Vec<ResolvedProperty> {
    properties
        .iter()
        .filter(|(key, value)| {
            let key = key.to_lowercase();
            let is_list = matches!(value, Value::List(_)) && !is_internal(&key);
            (is_list || key == ALIASES_KEY) && !is_defined(&key, schema)
        })
        .map(|(key, _)| ResolvedProperty::observe_list(key))
        .collect()
}

/// `key` is in lower case.
fn is_defined(key: &str, schema: &VaultSchema) -> bool {
    let mut properties = schema.properties().iter();
    properties.any(|property| property.key.as_str().to_lowercase() == key)
}

/// The properties of a note that the schema does not define, with a type for each.
pub fn observe_properties(properties: &PropertyMap, schema: &VaultSchema) -> Vec<ResolvedProperty> {
    properties
        .iter()
        .filter(|(key, value)| {
            let key = key.to_lowercase();
            is_scalar(value) && !is_internal(&key) && !is_defined(&key, schema)
        })
        .map(|(key, value)| ResolvedProperty::observe(key, Some(value)))
        .collect()
}

/// A key as a name for people: with spaces and capitals.
pub fn title_case(key: &str) -> String {
    let mut title = String::with_capacity(key.len());
    let mut follows_word = false;
    let mut follows_separator = false;
    for c in key.chars() {
        if matches!(c, '-' | '_') {
            if !follows_separator {
                title.push(' ');
            }
            follows_separator = true;
            follows_word = false;
            continue;
        }
        follows_separator = false;
        if follows_word {
            title.push(c);
        } else {
            title.extend(c.to_uppercase());
        }
        follows_word = !c.is_whitespace() && !c.is_ascii_punctuation();
    }
    title
}
