//! Fits the columns of incoming databases into the properties that a vault defines.

use std::collections::{HashMap, HashSet};

use properties::{
    BuiltInType, Color, Factory, Label, NewProperty, OptionId, PropertyDefinition, PropertyId,
    PropertyTypes, SchemaError, Value, VaultSchema,
};

/// Keys that mean something else in a note.
const RESERVED: [&str; 10] = [
    "alias",
    "aliases",
    "author",
    "cssclass",
    "cssclasses",
    "database",
    "icon",
    "pitaya-tags",
    "tag",
    "tags",
];

/// An incoming database, as far as the properties of its notes go.
#[derive(Clone, Debug)]
pub struct Table {
    pub name: String,
    pub columns: Vec<Column>,
}

#[derive(Clone, Debug)]
pub struct Column {
    pub name: Label,
    pub content: Content,
}

#[derive(Clone, Debug)]
pub enum Content {
    One(BuiltInType),
    /// The names of people. A note can have several.
    People,
    Choice {
        is_multiple: bool,
        options: Vec<(Label, Color)>,
    },
    /// Several links. No type of a vault holds them, so only the notes have this property.
    Links,
}

/// The property of the vault that a [`Column`] became.
#[derive(Clone, Debug)]
pub struct Fitted {
    pub key: String,
    /// What the app shows for it.
    pub name: String,
    /// By their labels in lower case.
    options: HashMap<String, OptionId>,
}

impl Fitted {
    /// What a note stores for the option with this label.
    pub fn option(&self, label: &str) -> Option<Value> {
        let id = self.options.get(&label.trim().to_lowercase())?;
        Some(Value::String(id.to_string()))
    }
}

/// What [`fit`] added to a schema.
#[derive(Clone, Debug, Default)]
pub struct Added {
    properties: Vec<PropertyId>,
    options: Vec<(PropertyId, OptionId)>,
}

impl Added {
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty() && self.options.is_empty()
    }

    /// Takes it out again, because the import that needed it stopped.
    pub fn remove(
        &self,
        schema: &mut VaultSchema,
        types: &PropertyTypes,
    ) -> Result<(), SchemaError> {
        for id in &self.properties {
            schema.remove(id);
        }
        for (property, option) in &self.options {
            if let Some(definition) = schema.by_id(property) {
                let mut definition = PropertyDefinition::clone(definition);
                definition.remove_option(option);
                schema.update(definition, types)?;
            }
        }
        Ok(())
    }
}

/// Finds or defines a property for every column of `tables`, in their order.
///
/// A property of the vault with the same name and the same type is used, and gets the options that it
/// does not have. Nothing else of the vault changes: when its property has another type, the column
/// gets a name of its own, such as `Status (Tasks)`.
pub fn fit(
    tables: &[Table],
    schema: &mut VaultSchema,
    types: &PropertyTypes,
    factory: &mut Factory<'_>,
) -> Result<(Vec<Vec<Fitted>>, Added), SchemaError> {
    let mut added = Added::default();
    let mut fitted: Vec<Vec<Option<Fitted>>> = Vec::with_capacity(tables.len());
    let mut used: Vec<HashSet<String>> = vec![HashSet::new(); tables.len()];
    for (table, used) in tables.iter().zip(&mut used) {
        let mut columns = Vec::with_capacity(table.columns.len());
        for column in &table.columns {
            columns.push(match column.content {
                Content::Links => None,
                _ => {
                    let id = defined(
                        column,
                        &table.name,
                        used,
                        schema,
                        types,
                        factory,
                        &mut added,
                    )?;
                    schema.by_id(&id).map(|definition| fitted_to(definition))
                }
            });
        }
        fitted.push(columns);
    }
    // Every definition is there now, so that none of them takes the key of a list.
    let keys: HashSet<_> = schema
        .properties()
        .iter()
        .flat_map(|property| [&property.key, &property.name])
        .map(|text| text.as_str().to_lowercase())
        .collect();
    let fitted = tables.iter().zip(fitted).zip(&mut used);
    let fitted = fitted.map(|((table, fitted), used)| {
        let columns = table.columns.iter().zip(fitted);
        let columns = columns.map(|(column, fitted)| {
            fitted.unwrap_or_else(|| {
                let is_free = |name: &str| {
                    let name = name.to_lowercase();
                    !keys.contains(&name) && !used.contains(&name) && !is_reserved(&name)
                };
                let name = names(&column.name, &table.name).find(|name| is_free(name));
                let name = name.unwrap_or_default();
                used.insert(name.to_lowercase());
                Fitted {
                    key: name.clone(),
                    name,
                    options: HashMap::new(),
                }
            })
        });
        columns.collect()
    });
    Ok((fitted.collect(), added))
}

fn is_reserved(key: &str) -> bool {
    RESERVED.contains(&key)
}

/// `Status`, `Status (Tasks)`, `Status (Tasks) 2` and so on.
fn names(name: &Label, table: &str) -> impl Iterator<Item = String> {
    let own = format!("{name} ({table})");
    let numbered = own.clone();
    [name.to_string(), own]
        .into_iter()
        .chain((2..).map(move |number| format!("{numbered} {number}")))
}

fn fitted_to(definition: &PropertyDefinition) -> Fitted {
    let options = definition.options().iter();
    Fitted {
        key: definition.key.to_string(),
        name: definition.name.to_string(),
        options: options
            .rev()
            .map(|option| (option.label.as_str().to_lowercase(), option.id.clone()))
            .collect(),
    }
}

fn defined(
    column: &Column,
    table: &str,
    used: &mut HashSet<String>,
    schema: &mut VaultSchema,
    types: &PropertyTypes,
    factory: &mut Factory<'_>,
    added: &mut Added,
) -> Result<PropertyId, SchemaError> {
    let (kind, is_multiple, options) = match &column.content {
        Content::One(kind) => (*kind, false, &[][..]),
        Content::People => (BuiltInType::Person, true, &[][..]),
        Content::Choice {
            is_multiple,
            options,
        } => (BuiltInType::Select, *is_multiple, &**options),
        Content::Links => (BuiltInType::Text, false, &[][..]),
    };
    for name in names(&column.name, table) {
        let wanted = name.to_lowercase();
        let known = schema.properties().iter().find(|known| {
            known.name.as_str().to_lowercase() == wanted
                || known.key.as_str().to_lowercase() == wanted
        });
        let mut definition = match known {
            None => {
                let name = Label::parse(&name).unwrap_or_else(|_| column.name.clone());
                let property = |key| NewProperty {
                    name: name.clone(),
                    kind: kind.into(),
                    key,
                };
                let mut new = PropertyDefinition::new(property(None), schema, types, factory);
                if is_reserved(new.key.as_str()) {
                    let is_free = |key: &String| schema.get(key).is_none();
                    let key = (2..).map(|number| format!("{}-{number}", new.key));
                    let key = key
                        .clone()
                        .find(is_free)
                        .and_then(|key| Label::parse(&key).ok());
                    new = PropertyDefinition::new(property(key), schema, types, factory);
                }
                new.multiple = is_multiple.then_some(true);
                added.properties.push(new.id.clone());
                schema.add(new.clone(), types)?;
                new
            }
            Some(known)
                if known.kind == kind.into()
                    && (known.multiple == Some(true)) == is_multiple
                    && !used.contains(known.key.as_str()) =>
            {
                PropertyDefinition::clone(known)
            }
            Some(_) => continue,
        };
        used.insert(definition.key.to_string());
        let mut labels: HashSet<_> = definition
            .options()
            .iter()
            .map(|option| option.label.as_str().to_lowercase())
            .collect();
        let before = labels.len();
        for (label, color) in options {
            if labels.insert(label.as_str().to_lowercase()) {
                let option = definition.add_option(label.clone(), Some(*color), factory);
                added.options.push((definition.id.clone(), option));
            }
        }
        let id = definition.id.clone();
        if labels.len() > before {
            schema.update(definition, types)?;
        }
        return Ok(id);
    }
    Err(SchemaError::DuplicateName(column.name.to_string()))
}
