use language::tr;
use std::{collections::BTreeMap, sync::Arc};

use rustc_hash::FxHashSet;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, ser::PrettyFormatter};
use uuid::Uuid;

use crate::{
    BaseType, BuiltInType, Factory, Label, NewProperty, PropertyDefinition, PropertyId,
    PropertyType, PropertyTypes,
};

const VERSION: u64 = 1;
const TAG_COLORS: &str = "tagColors";

#[derive(Debug, thiserror::Error)]
pub enum SchemaError {
    #[error("{}", tr!("the property schema cannot be read: {error}", error = .0))]
    Json(#[from] serde_json::Error),
    #[error(
        "{}",
        tr!("the property schema has version {version}, which this app does not know", version = .0)
    )]
    UnknownVersion(Json),
    #[error("{}", tr!("two properties have the id \"{id}\"", id = .0))]
    DuplicateId(PropertyId),
    #[error("{}", tr!("two properties have the key \"{key}\"", key = .0))]
    DuplicateKey(String),
    #[error("{}", tr!("two properties have the name \"{name}\"", name = .0))]
    DuplicateName(String),
    #[error("{}", tr!("two options have the id \"{id}\"", id = .0))]
    DuplicateOption(String),
    #[error("{}", tr!("the default option \"{option}\" does not exist", option = .0))]
    UnknownDefaultOption(String),
    #[error("{}", tr!("only a select property can have a default option"))]
    DefaultWithoutOptions,
    #[error("{}", tr!("the reserved property \"author\" must use the text type"))]
    ReservedAuthor,
    #[error("{}", tr!("the key \"{key}\" of a property cannot change", key = .0))]
    ChangedKey(String),
    #[error("{}", tr!("the schema has no property with the id \"{id}\"", id = .0))]
    MissingProperty(PropertyId),
}

/// The whole file of a [`VaultSchema`], so that an edit sees what other programs wrote.
#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct StoredSchema(Json);

impl Default for StoredSchema {
    fn default() -> Self {
        Self(serde_json::json!({ "version": VERSION, "properties": [] }))
    }
}

impl StoredSchema {
    /// Where it is in the folder for the state of a vault.
    pub const PATH: &str = "schema/properties.json";

    pub fn read(&self, types: &PropertyTypes) -> Result<VaultSchema, SchemaError> {
        VaultSchema::parse(&self.0.to_string(), types)
    }

    /// The file stays as it was when `edit` fails.
    pub fn edit<R>(
        &mut self,
        types: &PropertyTypes,
        edit: impl FnOnce(&mut VaultSchema, &PropertyTypes, &mut Factory<'_>) -> Result<R, SchemaError>,
    ) -> Result<(VaultSchema, R), SchemaError> {
        let mut schema = self.read(types)?;
        let mut factory = Factory {
            new_id: &mut Uuid::new_v4,
            now: jiff::Timestamp::now().into(),
        };
        let result = edit(&mut schema, types, &mut factory)?;
        self.0 = serde_json::from_str(&schema.to_json()?)?;
        Ok((schema, result))
    }

    /// The color of each tag. Nothing until someone who shares the vault chose one.
    pub fn tag_colors(&self) -> Option<BTreeMap<String, String>> {
        let colors = self.0.get(TAG_COLORS)?.as_object()?.iter();
        let colors = colors.filter_map(|(tag, color)| Some((tag.clone(), color.as_str()?.into())));
        Some(colors.collect())
    }

    pub fn set_tag_colors(&mut self, colors: BTreeMap<String, String>) {
        if let Json::Object(file) = &mut self.0 {
            let colors = colors.into_iter().map(|(tag, color)| (tag, color.into()));
            file.insert(TAG_COLORS.to_owned(), Json::Object(colors.collect()));
        }
    }
}

/// The properties that `schema/properties.json` defines for the whole vault.
///
/// Every definition in it is valid, and no two of them share an id, a key or a name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VaultSchema {
    properties: Vec<Arc<PropertyDefinition>>,
    /// Fields of a newer version of the app.
    other: Map<String, Json>,
}

#[derive(Deserialize)]
struct SchemaFile {
    version: Json,
    properties: Vec<PropertyDefinition>,
    #[serde(flatten)]
    other: Map<String, Json>,
}

#[derive(Serialize)]
struct WrittenSchema<'a> {
    version: u64,
    properties: &'a [Arc<PropertyDefinition>],
    #[serde(flatten)]
    other: &'a Map<String, Json>,
}

impl VaultSchema {
    /// Reads the content of the schema file.
    pub fn parse(json: &str, types: &PropertyTypes) -> Result<Self, SchemaError> {
        let file: SchemaFile = serde_json::from_str(json)?;
        if file.version.as_f64() != Some(VERSION as f64) {
            return Err(SchemaError::UnknownVersion(file.version));
        }
        let mut schema = Self {
            properties: Vec::with_capacity(file.properties.len()),
            other: file.other,
        };
        for property in file.properties {
            schema.add(property, types)?;
        }
        Ok(schema)
    }

    /// The content of the schema file.
    pub fn to_json(&self) -> Result<String, SchemaError> {
        let mut output = Vec::new();
        let formatter = PrettyFormatter::with_indent(b"\t");
        let mut serializer = serde_json::Serializer::with_formatter(&mut output, formatter);
        let schema = WrittenSchema {
            version: VERSION,
            properties: &self.properties,
            other: &self.other,
        };
        schema.serialize(&mut serializer)?;
        Ok(String::from_utf8_lossy(&output).into_owned())
    }

    pub fn properties(&self) -> &[Arc<PropertyDefinition>] {
        &self.properties
    }

    pub fn get(&self, key: &str) -> Option<&Arc<PropertyDefinition>> {
        self.properties
            .iter()
            .find(|property| property.key.as_str() == key)
    }

    pub fn by_id(&self, id: &PropertyId) -> Option<&Arc<PropertyDefinition>> {
        self.properties.iter().find(|property| property.id == *id)
    }

    /// The first property of a type. A vault has at most one of each system type in use.
    pub fn first_of(&self, kind: BuiltInType) -> Option<&Arc<PropertyDefinition>> {
        self.properties
            .iter()
            .find(|property| property.kind == PropertyType::BuiltIn(kind))
    }

    pub fn add(
        &mut self,
        property: PropertyDefinition,
        types: &PropertyTypes,
    ) -> Result<(), SchemaError> {
        self.check(&property, types)?;
        if self.by_id(&property.id).is_some() {
            return Err(SchemaError::DuplicateId(property.id));
        }
        self.properties.push(Arc::new(property));
        Ok(())
    }

    /// Replaces the definition that has the same id.
    pub fn update(
        &mut self,
        property: PropertyDefinition,
        types: &PropertyTypes,
    ) -> Result<(), SchemaError> {
        self.check(&property, types)?;
        let Some(current) = self
            .properties
            .iter_mut()
            .find(|current| current.id == property.id)
        else {
            return Err(SchemaError::MissingProperty(property.id));
        };
        if current.key != property.key {
            return Err(SchemaError::ChangedKey(current.key.to_string()));
        }
        *current = Arc::new(property);
        Ok(())
    }

    /// Changes the definition with this id.
    pub fn change<R>(
        &mut self,
        id: &PropertyId,
        types: &PropertyTypes,
        edit: impl FnOnce(&mut PropertyDefinition) -> R,
    ) -> Result<R, SchemaError> {
        let definition = self.by_id(id);
        let definition = definition.ok_or_else(|| SchemaError::MissingProperty(id.clone()))?;
        let mut definition = PropertyDefinition::clone(definition);
        let result = edit(&mut definition);
        self.update(definition, types)?;
        Ok(result)
    }

    /// Adds a property, under the first free name when another one has its name.
    pub fn define(
        &mut self,
        new: NewProperty,
        types: &PropertyTypes,
        factory: &mut Factory<'_>,
    ) -> Result<Arc<PropertyDefinition>, SchemaError> {
        let new = NewProperty {
            name: self.free_name(&new.name),
            ..new
        };
        let definition = PropertyDefinition::new(new, self, types, factory);
        self.add(definition.clone(), types)?;
        Ok(definition.into())
    }

    /// The name, or the first one with a number that no property has.
    fn free_name(&self, name: &Label) -> Label {
        let is_taken = |name: &str| {
            let mut properties = self.properties.iter();
            properties.any(|known| known.name.as_str().to_lowercase() == name.to_lowercase())
        };
        let numbered = (2..).map(|number| format!("{name} {number}"));
        let mut names = std::iter::once(name.to_string()).chain(numbered);
        let free = names.find(|name| !is_taken(name));
        free.and_then(|free| Label::parse(&free).ok())
            .unwrap_or_else(|| name.clone())
    }

    /// Forgets a property. Notes keep their values.
    pub fn remove(&mut self, id: &PropertyId) -> Option<Arc<PropertyDefinition>> {
        let index = self
            .properties
            .iter()
            .position(|property| property.id == *id)?;
        Some(self.properties.remove(index))
    }

    /// Checks a definition on its own and against the others.
    fn check(
        &self,
        property: &PropertyDefinition,
        types: &PropertyTypes,
    ) -> Result<(), SchemaError> {
        let key = property.key.as_str().to_lowercase();
        let name = property.name.as_str().to_lowercase();
        for other in self
            .properties
            .iter()
            .filter(|other| other.id != property.id)
        {
            if other.key.as_str().to_lowercase() == key {
                return Err(SchemaError::DuplicateKey(property.key.to_string()));
            }
            if other.name.as_str().to_lowercase() == name {
                return Err(SchemaError::DuplicateName(property.name.to_string()));
            }
        }
        if key == "author" && property.kind != PropertyType::BuiltIn(BuiltInType::Text) {
            return Err(SchemaError::ReservedAuthor);
        }
        let default = property.default_option_id.as_ref();
        match types.base(&property.kind) {
            Some(BaseType::Select) => {
                let mut ids = FxHashSet::default();
                for option in property.options() {
                    if !ids.insert(&option.id) {
                        return Err(SchemaError::DuplicateOption(option.id.to_string()));
                    }
                }
                match default.filter(|id| !ids.contains(id)) {
                    Some(id) => Err(SchemaError::UnknownDefaultOption(id.to_string())),
                    None => Ok(()),
                }
            }
            Some(_) if default.is_some() => Err(SchemaError::DefaultWithoutOptions),
            _ => Ok(()),
        }
    }
}
