use markdown::{FrontmatterError, Patch, PatchError, PropertyChange, Value, patch_frontmatter};

use crate::{
    BaseType, EditError, PropertyMap, PropertyTypes, ResolvedProperty, VaultSchema,
    property_change, read_draft, toggle_value, value_list,
};

/// What a control does with a value. An empty value takes the property away.
#[derive(Clone, Debug, PartialEq)]
pub enum ValueEdit {
    Set(Value),
    /// Selects an option, a tag, a person or an item of a list, or takes it out when it is there.
    Choose(String),
    /// Adds an option with this name to a property and selects it.
    ChooseNew(String),
    /// What the user typed.
    Draft(String),
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum ValueEditError {
    #[error(transparent)]
    Frontmatter(#[from] FrontmatterError),
    #[error(transparent)]
    Patch(#[from] PatchError),
    #[error(transparent)]
    Value(#[from] EditError),
}

impl ValueEdit {
    /// The change to the text of a note.
    pub fn patch(
        &self,
        source: &str,
        property: &ResolvedProperty,
        schema: &VaultSchema,
        types: &PropertyTypes,
    ) -> Result<Patch, ValueEditError> {
        let value = match self {
            Self::Set(value) => value.clone(),
            Self::Draft(text) => read_draft(&property.kind(), types, text)?.unwrap_or(Value::Null),
            Self::Choose(item) | Self::ChooseNew(item) => {
                let properties = PropertyMap::read(source)?;
                chosen(property, types, properties.get(property.key()), item)
            }
        };
        let change = match property {
            // It stays when its last value goes.
            ResolvedProperty::List { key, .. } if value != Value::Null => PropertyChange::Set {
                key: key.clone(),
                value,
            },
            property => property_change(schema, types, property.key(), value)?,
        };
        Ok(patch_frontmatter(source, &[change])?)
    }
}

fn chosen(
    property: &ResolvedProperty,
    types: &PropertyTypes,
    current: Option<&Value>,
    item: &str,
) -> Value {
    if matches!(property, ResolvedProperty::List { .. }) {
        return toggled_item(current, item);
    }
    if property.base(types) == BaseType::Tags {
        return toggled_tag(current, item);
    }
    match property.definition() {
        Some(definition) if definition.holds_many(types) => {
            toggle_value(definition, types, current, item)
        }
        _ if current.is_some_and(|current| current.to_text() == item) => Value::Null,
        _ => Value::String(item.to_owned()),
    }
}

/// The other values stay as they are, also those that are no text.
fn toggled_item(current: Option<&Value>, item: &str) -> Value {
    let mut items = value_list(current).to_vec();
    match items.iter().position(|value| value.to_text() == item) {
        Some(index) => {
            items.remove(index);
        }
        None => items.push(Value::String(item.to_owned())),
    }
    Value::List(items)
}

fn toggled_tag(current: Option<&Value>, tag: &str) -> Value {
    let mut tags = tag_list(current);
    let count = tags.len();
    tags.retain(|listed| listed.to_lowercase() != tag.to_lowercase());
    if tags.len() == count {
        tags.push(tag.to_owned());
    }
    Value::List(tags.into_iter().map(Value::String).collect())
}

/// The tags in a value, also when it is a text and not a list.
pub fn tag_list(value: Option<&Value>) -> Vec<String> {
    let tags = value_list(value).iter();
    tags.map(|tag| tag.to_text().trim_start_matches('#').to_owned())
        .collect()
}
