use gpui::{App, Entity, Task};
use markdown::{FrontmatterError, Patch, PatchError, PropertyChange, patch_frontmatter};
use note_edit::{EditError, edit_note};
use properties::{
    BaseType, Factory, IdError, Label, PropertyDefinition, PropertyMap, PropertyTypes,
    ResolvedProperty, Value, VaultSchema, property_change, read_draft, toggle_value, value_list,
};
use vault::VaultPath;
use workspace::{ChangeWait, OpenVault, note_title};

use crate::{VaultProperties, VaultSchemaError};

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
    Value(#[from] properties::EditError),
}

#[derive(Debug, thiserror::Error)]
pub enum PropertyEditError {
    #[error(transparent)]
    Note(#[from] EditError<ValueEditError>),
    #[error(transparent)]
    Schema(#[from] VaultSchemaError),
    #[error(transparent)]
    Name(#[from] IdError),
}

/// The change to the text of a note.
fn plan(
    source: &str,
    property: &ResolvedProperty,
    edit: &ValueEdit,
    schema: &VaultSchema,
    types: &PropertyTypes,
) -> Result<Patch, ValueEditError> {
    let value = match edit {
        ValueEdit::Set(value) => value.clone(),
        ValueEdit::Draft(text) => read_draft(&property.kind(), types, text)?.unwrap_or(Value::Null),
        ValueEdit::Choose(item) | ValueEdit::ChooseNew(item) => {
            let properties = PropertyMap::read(source)?;
            chosen(property, types, properties.get(property.key()), item)
        }
    };
    let change = match property {
        // It stays when its last value goes.
        ResolvedProperty::List { key, .. } => PropertyChange::Set {
            key: key.clone(),
            value,
        },
        property => property_change(schema, types, property.key(), value)?,
    };
    Ok(patch_frontmatter(source, &[change])?)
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
pub(crate) fn tag_list(value: Option<&Value>) -> Vec<String> {
    let tags = value_list(value).iter();
    tags.map(|tag| tag.to_text().trim_start_matches('#').to_owned())
        .collect()
}

/// Changes a property of a note and saves it. The user can undo it in an open note.
pub fn edit_property(
    vault: &Entity<OpenVault>,
    note: VaultPath,
    property: ResolvedProperty,
    edit: ValueEdit,
    cx: &mut App,
) -> Task<Result<(), PropertyEditError>> {
    let change = vault.update(cx, |vault, _| {
        vault.begin_change(note_title(&note), ChangeWait::Disk)
    });
    let changed = change_note(vault, note, property, edit, cx);
    cx.spawn(async move |_| {
        let changed = changed.await;
        if changed.is_err() {
            change.fail();
        }
        changed
    })
}

fn change_note(
    vault: &Entity<OpenVault>,
    note: VaultPath,
    property: ResolvedProperty,
    edit: ValueEdit,
    cx: &mut App,
) -> Task<Result<(), PropertyEditError>> {
    let properties = VaultProperties::of(vault, cx);
    let vault = vault.clone();
    cx.spawn(async move |cx| {
        let edit = match (edit, property.definition()) {
            (ValueEdit::ChooseNew(name), Some(definition)) => {
                let name = Label::parse(&name)?;
                let id = definition.id.clone();
                let added = properties.update(cx, |properties, cx| {
                    let add = move |definition: &mut PropertyDefinition, factory: &mut Factory| {
                        definition.add_option(name.clone(), None, factory)
                    };
                    properties.change_property(id, add, cx)
                });
                ValueEdit::Choose(added.await?.to_string())
            }
            (edit, _) => edit,
        };
        let (schema, types) = properties.read_with(cx, |properties, _| {
            (properties.schema().clone(), properties.types().clone())
        });
        let plan = move |source: &str| Ok((plan(source, &property, &edit, &schema, &types)?, ()));
        Ok(edit_note(&vault, &note, plan, cx).await?)
    })
}
