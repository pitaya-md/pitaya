use language::Language;
use language::tr;
use markdown::Value;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use serde_json::{Value as Json, ser::PrettyFormatter};

use super::{
    DatabaseConfig, RowTemplate, View, ViewKind,
    config::{read_map, set_some, take, take_text, text},
};
use crate::{
    BuiltInType, Color, Factory, Label, NewProperty, PropertyDefinition, PropertyMap, PropertyType,
    PropertyTypes, SchemaError, VaultSchema,
    property_map::{from_json, to_json},
};

/// A database that people can share: its properties, views, row templates and example notes.
#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub hint: String,
    pub properties: Vec<PresetProperty>,
    /// The ids of these views are not part of the preset.
    pub views: Vec<View>,
    /// The values of select properties are the labels of their options.
    pub samples: Vec<PresetNote>,
    /// The ids of these templates are not part of the preset.
    pub templates: Vec<RowTemplate>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PresetProperty {
    pub key: Label,
    pub name: Label,
    pub kind: PropertyType,
    pub multiple: bool,
    pub options: Vec<PresetOption>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PresetOption {
    pub label: Label,
    pub color: Color,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PresetNote {
    pub title: String,
    pub properties: PropertyMap,
    pub body: String,
}

/// A preset that fits the schema of one vault.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltPreset {
    /// The schema with the properties and options that it did not have.
    pub schema: VaultSchema,
    pub changes_schema: bool,
    pub config: DatabaseConfig,
    pub samples: Vec<PresetNote>,
}

#[derive(Debug, thiserror::Error)]
pub enum PresetError {
    #[error("{}", tr!("the preset cannot be read: {error}", error = .0))]
    Json(#[from] serde_json::Error),
    #[error("{}", tr!("a preset needs a name, properties and views"))]
    Incomplete,
}

const SAMPLE_LIMIT: usize = 3;

impl Preset {
    /// Reads a preset file. Properties, views and notes that are not complete are left out.
    pub fn parse(json: &str) -> Result<Self, PresetError> {
        Self::from_json(&serde_json::from_str(json)?)
    }

    /// The presets that the app offers, the empty one first.
    pub fn built_in() -> Result<Vec<Self>, PresetError> {
        Self::built_in_for(language::current())
    }

    fn built_in_for(language: Language) -> Result<Vec<Self>, PresetError> {
        let json = match language {
            Language::English => include_str!("presets.json"),
            Language::Portuguese => include_str!("presets.pt-BR.json"),
        };
        let presets: Vec<Json> = serde_json::from_str(json)?;
        presets.iter().map(Self::from_json).collect()
    }

    fn from_json(json: &Json) -> Result<Self, PresetError> {
        let mut fields = read_map(&from_json(json)).ok_or(PresetError::Incomplete)?;
        let (Value::String(name), Value::List(properties), Value::List(views)) = (
            take(&mut fields, "name"),
            take(&mut fields, "properties"),
            take(&mut fields, "views"),
        ) else {
            return Err(PresetError::Incomplete);
        };
        let mut text_or = |key, default: &str| match take(&mut fields, key) {
            Value::String(text) => text,
            _ => default.to_owned(),
        };
        let (id, hint) = (text_or("id", &name), text_or("hint", ""));
        let mut list = |key| match take(&mut fields, key) {
            Value::List(items) => items,
            _ => Vec::new(),
        };
        let view = |value| View::read_fields(String::new(), read_map(value)?);
        let template = |value| RowTemplate::read_fields(String::new(), read_map(value)?);
        Ok(Self {
            id,
            hint,
            name,
            properties: properties.iter().filter_map(PresetProperty::read).collect(),
            views: views.iter().filter_map(view).collect(),
            samples: list("samples")
                .iter()
                .filter_map(PresetNote::read)
                .collect(),
            templates: list("rowTemplates").iter().filter_map(template).collect(),
        })
    }

    /// The content of a preset file.
    pub fn to_json(&self) -> Result<String, PresetError> {
        let list = |items: Vec<Value>| (!items.is_empty()).then_some(Value::List(items));
        let mut fields = PropertyMap::default();
        fields.set("id", text(&self.id));
        fields.set("name", text(&self.name));
        fields.set("hint", text(&self.hint));
        let properties = self.properties.iter().map(PresetProperty::to_value);
        fields.set("properties", Value::List(properties.collect()));
        let views = self
            .views
            .iter()
            .map(|view| view.write_fields(PropertyMap::default()));
        fields.set("views", Value::List(views.collect()));
        let samples = self.samples.iter().map(PresetNote::to_value);
        fields.set("samples", Value::List(samples.collect()));
        let templates = self
            .templates
            .iter()
            .map(|template| template.write_fields(PropertyMap::default()));
        set_some(&mut fields, "rowTemplates", list(templates.collect()));

        let mut output = Vec::new();
        let formatter = PrettyFormatter::with_indent(b"\t");
        to_json(&fields.into_value()).serialize(&mut serde_json::Serializer::with_formatter(
            &mut output,
            formatter,
        ))?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    /// Makes a preset of a database, with up to three of `notes` as examples.
    pub fn from_database(
        name: &str,
        hint: &str,
        config: &DatabaseConfig,
        schema: &VaultSchema,
        notes: &[PresetNote],
    ) -> Self {
        let notes = &notes[..notes.len().min(SAMPLE_LIMIT)];
        let mut seen = FxHashSet::default();
        let keys = config
            .views
            .iter()
            .flat_map(View::keys)
            .chain(
                config
                    .templates
                    .iter()
                    .flat_map(|template| template.properties.keys()),
            )
            .chain(notes.iter().flat_map(|note| note.properties.keys()));
        let properties = keys
            .filter(|key| seen.insert(*key))
            .filter_map(|key| schema.get(key))
            .map(|definition| PresetProperty::from_definition(definition))
            .collect();
        // A preset opens with its first view.
        let opening = config.opening_view().map(|view| &view.id);
        let (first, others): (Vec<_>, Vec<_>) =
            (config.views.iter()).partition(|view| Some(&view.id) == opening);
        let views = first.into_iter().chain(others).cloned().map(|view| View {
            id: String::new(),
            order: Vec::new(),
            ..view
        });
        Self {
            id: name.to_owned(),
            name: name.to_owned(),
            hint: hint.to_owned(),
            properties,
            views: views.collect(),
            samples: notes.iter().map(|note| note.to_sample(schema)).collect(),
            templates: config.templates.iter().cloned().collect(),
        }
    }

    /// Fits the preset to a vault. Properties that the vault has are used as they are.
    pub fn build(
        &self,
        schema: &VaultSchema,
        types: &PropertyTypes,
        factory: &mut Factory<'_>,
    ) -> Result<BuiltPreset, SchemaError> {
        let mut built = schema.clone();
        let mut changes_schema = false;
        let mut keys = FxHashMap::default();
        for property in &self.properties {
            let key = property.key.as_str().to_lowercase();
            let existing = built
                .properties()
                .iter()
                .find(|existing| existing.key.as_str().to_lowercase() == key)
                .cloned();
            let definition = match existing {
                Some(existing) => {
                    let mut updated = PropertyDefinition::clone(&existing);
                    if existing.kind == BuiltInType::Select.into() {
                        property.add_options(&mut updated, factory);
                    }
                    if updated != *existing {
                        built.update(updated, types)?;
                        changes_schema = true;
                    }
                    existing
                }
                None => {
                    let created = property.create(&built, types, factory);
                    let key = created.key.clone();
                    built.add(created, types)?;
                    changes_schema = true;
                    keys.insert(property.key.as_str(), key.to_string());
                    continue;
                }
            };
            keys.insert(property.key.as_str(), definition.key.to_string());
        }

        let rename = |key: &mut String| {
            if let Some(renamed) = keys.get(key.as_str()) {
                key.clone_from(renamed);
            }
        };
        let mut config = DatabaseConfig {
            default_view: None,
            views: super::Entries::default(),
            templates: super::Entries::default(),
            other: PropertyMap::default(),
        };
        for view in &self.views {
            let id = config.add_view(view.kind);
            if let Some(added) = config.view_mut(&id) {
                *added = View { id, ..view.clone() };
                added.keys_mut().for_each(rename);
            }
        }
        if config.views.is_empty() {
            config.add_view(ViewKind::Table);
        }
        let renamed = |properties: &PropertyMap| -> PropertyMap {
            properties
                .iter()
                .map(|(key, value)| {
                    let mut key = key.to_owned();
                    rename(&mut key);
                    (key, value.clone())
                })
                .collect()
        };
        config.templates = (1..)
            .zip(&self.templates)
            .map(|(number, template)| RowTemplate {
                id: format!("template-{number}"),
                properties: renamed(&template.properties),
                ..template.clone()
            })
            .collect();
        let samples = self
            .samples
            .iter()
            .map(|sample| PresetNote {
                title: sample.title.clone(),
                properties: with_option_ids(renamed(&sample.properties), &built),
                body: sample.body.clone(),
            })
            .collect();
        Ok(BuiltPreset {
            schema: built,
            changes_schema,
            config,
            samples,
        })
    }
}

/// The values of properties that the vault defines, without what the app writes by itself.
pub fn shared_values(properties: &PropertyMap, schema: &VaultSchema) -> PropertyMap {
    let is_known = |key: &str| {
        let kind = schema.get(key).map(|definition| &definition.kind);
        kind.is_some_and(|kind| {
            !matches!(
                kind,
                PropertyType::BuiltIn(
                    BuiltInType::CreatedTime
                        | BuiltInType::CreatedBy
                        | BuiltInType::LastEditedTime
                        | BuiltInType::LastEditedBy
                        | BuiltInType::Id
                )
            )
        })
    };
    let values = properties.iter().filter(|(key, _)| is_known(key));
    values
        .map(|(key, value)| (key.to_owned(), value.clone()))
        .collect()
}

/// Replaces the labels of select options by their ids. A label without an option goes away.
fn with_option_ids(properties: PropertyMap, schema: &VaultSchema) -> PropertyMap {
    let replace = |(key, value): (String, Value)| {
        let select = schema
            .get(&key)
            .filter(|definition| definition.kind == BuiltInType::Select.into());
        let (Some(definition), Value::String(label)) = (select, &value) else {
            return Some((key, value));
        };
        let label = label.to_lowercase();
        let option = definition
            .options()
            .iter()
            .find(|option| option.label.as_str().to_lowercase() == label)?;
        let id = text(option.id.as_str());
        let value = if definition.multiple == Some(true) {
            Value::List(vec![id])
        } else {
            id
        };
        Some((key, value))
    };
    properties.into_iter().filter_map(replace).collect()
}

impl PresetProperty {
    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let mut label = |key| Label::parse(&take_text(&mut fields, key)?).ok();
        let (key, name, kind) = (label("key")?, label("name")?, label("type")?);
        let options = match take(&mut fields, "options") {
            Value::List(options) => options,
            _ => Vec::new(),
        };
        Some(Self {
            key,
            name,
            kind: PropertyType::parse(kind.as_str()),
            multiple: take(&mut fields, "multiple") == Value::Bool(true),
            options: options.iter().filter_map(PresetOption::read).collect(),
        })
    }

    fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("key", text(self.key.as_str()));
        fields.set("name", text(self.name.as_str()));
        fields.set("type", text(self.kind.name()));
        if self.multiple {
            fields.set("multiple", Value::Bool(true));
        }
        if !self.options.is_empty() {
            let options = self.options.iter().map(|option| {
                let label = ("label".to_owned(), text(option.label.as_str()));
                let color = ("color".to_owned(), text(&option.color.to_string()));
                Value::Map(vec![label, color])
            });
            fields.set("options", Value::List(options.collect()));
        }
        fields.into_value()
    }

    fn from_definition(definition: &PropertyDefinition) -> Self {
        let options = definition.options().iter().map(|option| PresetOption {
            label: option.label.clone(),
            color: option.color,
        });
        Self {
            key: definition.key.clone(),
            name: definition.name.clone(),
            kind: definition.kind.clone(),
            multiple: definition.multiple == Some(true),
            options: options.collect(),
        }
    }

    fn create(
        &self,
        schema: &VaultSchema,
        types: &PropertyTypes,
        factory: &mut Factory<'_>,
    ) -> PropertyDefinition {
        let property = NewProperty {
            name: self.name.clone(),
            kind: self.kind.clone(),
            key: Some(self.key.clone()),
        };
        let mut definition = PropertyDefinition::new(property, schema, types, factory);
        if definition.options.is_some() {
            self.add_options(&mut definition, factory);
        }
        definition.multiple = self.multiple.then_some(true);
        definition
    }

    fn add_options(&self, definition: &mut PropertyDefinition, factory: &mut Factory<'_>) {
        for option in &self.options {
            let label = option.label.as_str().to_lowercase();
            let is_known = definition
                .options()
                .iter()
                .any(|known| known.label.as_str().to_lowercase() == label);
            if !is_known {
                definition.add_option(option.label.clone(), Some(option.color), factory);
            }
        }
    }
}

impl PresetOption {
    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let label = Label::parse(&take_text(&mut fields, "label")?).ok()?;
        let color = take_text(&mut fields, "color")?;
        let color = Color::parse(&color).ok()?;
        Some(Self { label, color })
    }
}

impl PresetNote {
    fn read(value: &Value) -> Option<Self> {
        let mut fields = read_map(value)?;
        let Value::String(title) = take(&mut fields, "title") else {
            return None;
        };
        Some(Self {
            title,
            properties: read_map(&take(&mut fields, "values")).unwrap_or_default(),
            body: match take(&mut fields, "body") {
                Value::String(body) => body,
                _ => String::new(),
            },
        })
    }

    fn to_value(&self) -> Value {
        let mut fields = PropertyMap::default();
        fields.set("title", text(&self.title));
        fields.set("values", self.properties.clone().into_value());
        if !self.body.is_empty() {
            fields.set("body", text(&self.body));
        }
        fields.into_value()
    }

    /// Keeps the values that mean something in another vault.
    fn to_sample(&self, schema: &VaultSchema) -> Self {
        let sample_value = |(key, value): (&str, &Value)| {
            let select = schema
                .get(key)
                .filter(|definition| definition.kind == BuiltInType::Select.into());
            let value = match (select, value) {
                (Some(definition), value) => {
                    let id = match value {
                        Value::List(items) => items.first()?,
                        value => value,
                    };
                    let Value::String(id) = id else {
                        return None;
                    };
                    text(definition.option(id)?.label.as_str())
                }
                (None, Value::Null | Value::List(_) | Value::Map(_)) => return None,
                (None, value) => value.clone(),
            };
            Some((key.to_owned(), value))
        };
        let has_text = !crate::text::trim(&self.body).is_empty();
        Self {
            title: self.title.clone(),
            properties: self.properties.iter().filter_map(sample_value).collect(),
            body: if has_text {
                self.body.clone()
            } else {
                String::new()
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn built_in_presets_are_the_same_in_every_language() {
        let shape = |language| {
            let presets = Preset::built_in_for(language).unwrap();
            let shape = presets.into_iter().map(|preset| {
                let properties = preset.properties.into_iter();
                let properties = properties.map(|it| (it.key, it.kind, it.options.len()));
                let views = preset.views.iter().map(|view| view.kind);
                (
                    preset.id,
                    properties.collect::<Vec<_>>(),
                    views.collect::<Vec<_>>(),
                    preset.samples.len(),
                )
            });
            shape.collect::<Vec<_>>()
        };
        assert_eq!(shape(Language::Portuguese), shape(Language::English));
    }
}
