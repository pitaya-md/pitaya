use language::tr;
use markdown::{PropertyChange, Value};

use crate::{
    BaseType, InvalidValue, PropertyDefinition, PropertyMap, PropertyType, PropertyTypes,
    VaultSchema, is_empty,
    property_map::whole_number,
    text::{parse_number, trim},
    value_list,
};

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum EditError {
    #[error(
        "{}",
        tr!("the plugin that adds the property type \"{type_name}\" is not active", type_name = .0)
    )]
    UnavailableType(PropertyType),
    #[error("{}", tr!("only the app can change \"{name}\"", name = .0))]
    ReadOnly(String),
    #[error(transparent)]
    Invalid(#[from] InvalidValue),
}

/// The keyboard that a text field needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputKind {
    Text,
    Number,
    Email,
    Url,
    Phone,
}

/// Checks a value that a person sets. An empty value removes the property. It can wait for the
/// plugin that adds the type, so it must not run on a thread that draws the interface.
pub fn property_change(
    schema: &VaultSchema,
    types: &PropertyTypes,
    key: &str,
    value: Value,
) -> Result<PropertyChange, EditError> {
    let key = key.to_owned();
    if is_empty(&value) {
        return Ok(PropertyChange::Remove { key });
    }
    let Some(definition) = schema.get(&key) else {
        return Ok(PropertyChange::Set { key, value });
    };
    let unavailable = || EditError::UnavailableType(definition.kind.clone());
    let info = types.info(&definition.kind).ok_or_else(unavailable)?;
    if info.read_only {
        return Err(EditError::ReadOnly(definition.name.to_string()));
    }
    let encode = |value| -> Result<Value, EditError> {
        let encoded = types.encode(&definition.kind, value);
        Ok(encoded.ok_or_else(unavailable)??)
    };
    let value = if definition.holds_many(types) {
        let items = match value {
            Value::List(items) => items,
            value => vec![value],
        };
        Value::List(items.into_iter().map(encode).collect::<Result<_, _>>()?)
    } else {
        encode(value)?
    };
    Ok(PropertyChange::Set { key, value })
}

/// Adds the properties of a template that the note does not have yet.
pub fn missing_property_changes(note: &PropertyMap, template: &PropertyMap) -> Vec<PropertyChange> {
    template
        .iter()
        .filter(|(key, _)| !note.contains_key(key))
        .map(|(key, value)| PropertyChange::Set {
            key: key.to_owned(),
            value: match value {
                Value::Null => Value::String(String::new()),
                value => value.clone(),
            },
        })
        .collect()
}

/// Selects `item`, or takes it out of a property that holds many.
pub fn toggle_value(
    definition: &PropertyDefinition,
    types: &PropertyTypes,
    current: Option<&Value>,
    item: &str,
) -> Value {
    if !definition.holds_many(types) {
        return Value::String(item.to_owned());
    }
    let mut values: Vec<_> = value_list(current)
        .iter()
        .map(|value| value.to_text().into_owned())
        .collect();
    let count = values.len();
    values.retain(|value| value != item);
    if values.len() == count {
        values.push(item.to_owned());
    }
    Value::List(values.into_iter().map(Value::String).collect())
}

/// Reads what a person typed in a text field. An empty field has no value. The rules of a plugin
/// are left to [`property_change`].
pub fn read_draft(
    kind: &PropertyType,
    types: &PropertyTypes,
    draft: &str,
) -> Result<Option<Value>, EditError> {
    let text = trim(draft);
    if text.is_empty() {
        return Ok(None);
    }
    let base = types
        .base(kind)
        .ok_or_else(|| EditError::UnavailableType(kind.clone()))?;
    let value = if base == BaseType::Number {
        whole_number(parse_number(text).ok_or(InvalidValue::NotNumber)?)
    } else {
        Value::String(text.to_owned())
    };
    if let PropertyType::BuiltIn(built_in) = kind {
        built_in.validate(&value)?;
    }
    Ok(Some(value))
}

pub fn input_kind(base: BaseType) -> InputKind {
    match base {
        BaseType::Number => InputKind::Number,
        BaseType::Email => InputKind::Email,
        BaseType::Url => InputKind::Url,
        BaseType::Phone => InputKind::Phone,
        _ => InputKind::Text,
    }
}

/// The address that a click on the value opens.
pub fn property_link(base: BaseType, value: &str) -> Option<String> {
    let text = trim(value);
    if text.is_empty() {
        return None;
    }
    match base {
        BaseType::Url if has_scheme(text) => Some(text.to_owned()),
        BaseType::Url => Some(format!("https://{text}")),
        BaseType::Email => Some(format!("mailto:{text}")),
        BaseType::Phone => {
            let digits: String = text
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '+')
                .collect();
            Some(format!("tel:{digits}"))
        }
        _ => None,
    }
}

fn has_scheme(text: &str) -> bool {
    text.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"+.-".contains(&byte))
    })
}
