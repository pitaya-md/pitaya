use indexmap::IndexMap;
use jiff::Timestamp;
use language::tr;
use markdown::{PatchError, PropertyChange, patch_frontmatter};
use properties::{
    Factory, PropertyTypes, SchemaError, VaultSchema,
    database::{Preset, PresetError},
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;
use vault::{FileName, NameError};

use crate::{NewTemplate, library::DEFAULT_FILE_NAME};

const FORMAT: u64 = 1;
const NOTE_FIELDS: &str = "template.json";
const NOTE_BODY: &str = "template.md";
const DATABASE: &str = "database.json";

/// Nobody can look through more of a template of a stranger before they add it.
const MOST_PARTS: usize = 200;

/// A template as people share it: the content of one file that has everything the template needs.
#[derive(Clone, Debug, PartialEq)]
pub enum Bundle {
    Note(NewTemplate),
    Database(Preset),
}

#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    #[error("{}", tr!("the shared template cannot be read: {error}", error = .0))]
    Json(#[from] serde_json::Error),
    #[error("{}", tr!("the shared template has a format that this version does not know"))]
    Format,
    #[error("{}", tr!("the shared template has no \"{file}\"", file = .0))]
    MissingFile(&'static str),
    #[error("{}", tr!("the shared template has no name"))]
    NoName,
    #[error("{}", tr!("a custom value of the shared template is not valid"))]
    CustomValue,
    #[error("{}", tr!("the shared template would add more than {MOST_PARTS} things of one kind"))]
    TooLarge,
    #[error("{}", tr!("an example note of the shared template has a name that no file can have: \
                       {error}", error = .0))]
    ExampleName(#[from] NameError),
    #[error(
        "{}",
        tr!("the properties of the shared template do not fit together: {error}", error = .0)
    )]
    Properties(#[from] SchemaError),
    #[error(transparent)]
    Values(#[from] PatchError),
    #[error(transparent)]
    Preset(#[from] PresetError),
}

#[derive(Deserialize)]
struct RawBundle {
    format: Value,
    #[serde(default)]
    kind: Value,
    files: Vec<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NoteFields<'a> {
    name: &'a str,
    description: &'a str,
    target_folder_pattern: &'a str,
    file_name_pattern: &'a str,
    ask_name: bool,
    custom_placeholders: &'a IndexMap<String, String>,
}

impl Bundle {
    pub fn parse(json: &[u8]) -> Result<Self, BundleError> {
        let raw: RawBundle = serde_json::from_slice(json)?;
        if raw.format.as_f64() != Some(FORMAT as f64) {
            return Err(BundleError::Format);
        }
        let file = |path: &'static str| {
            raw.files
                .iter()
                .filter(|file| file["path"] == path)
                .find_map(|file| file["content"].as_str())
                .ok_or(BundleError::MissingFile(path))
        };
        if raw.kind == "database" {
            return Ok(Self::Database(Preset::parse(file(DATABASE)?)?));
        }
        let body = file(NOTE_BODY)?.to_owned();
        let fields = serde_json::from_str(file(NOTE_FIELDS)?)?;
        Ok(Self::Note(note(&fields, body)?))
    }

    /// Reads a template of a stranger. It refuses what would fill a vault or stop halfway.
    pub fn parse_public(json: &[u8]) -> Result<Self, BundleError> {
        let bundle = Self::parse(json)?;
        match &bundle {
            Self::Note(template) => {
                let values = template.custom_placeholders.as_ref();
                check_counts([values.map_or(0, IndexMap::len)])?;
            }
            Self::Database(preset) => drop(files_of(preset)?),
        }
        Ok(bundle)
    }

    /// The notes that the template brings, each with its name and its text. The text of a database
    /// has its views with their filters, and its row templates.
    pub fn notes(&self) -> Result<Vec<(String, String)>, BundleError> {
        match self {
            Self::Note(template) => Ok(vec![(template.name.clone(), template.body.clone())]),
            Self::Database(preset) => files_of(preset),
        }
    }

    pub fn to_json(&self) -> Result<Vec<u8>, BundleError> {
        let file = |path: &str, content: &str| json!({ "path": path, "content": content });
        let (kind, files) = match self {
            Self::Note(template) => {
                let no_values = IndexMap::new();
                let fields = NoteFields {
                    name: &template.name,
                    description: &template.description,
                    target_folder_pattern: &template.target_folder_pattern,
                    file_name_pattern: template
                        .file_name_pattern
                        .as_deref()
                        .unwrap_or(DEFAULT_FILE_NAME),
                    ask_name: template.ask_name.unwrap_or(true),
                    custom_placeholders: template
                        .custom_placeholders
                        .as_ref()
                        .unwrap_or(&no_values),
                };
                let fields = serde_json::to_string_pretty(&fields)?;
                let files = vec![file(NOTE_FIELDS, &fields), file(NOTE_BODY, &template.body)];
                ("note", files)
            }
            Self::Database(preset) => ("database", vec![file(DATABASE, &preset.to_json()?)]),
        };
        let bundle = json!({ "format": FORMAT, "kind": kind, "files": files });
        Ok(serde_json::to_vec(&bundle)?)
    }
}

fn check_counts(counts: impl IntoIterator<Item = usize>) -> Result<(), BundleError> {
    match counts.into_iter().any(|count| count > MOST_PARTS) {
        true => Err(BundleError::TooLarge),
        false => Ok(()),
    }
}

/// Makes the notes of a database from the preset, without a vault. Select properties have the labels
/// of their options.
fn files_of(preset: &Preset) -> Result<Vec<(String, String)>, BundleError> {
    check_counts([
        preset.properties.len(),
        preset.views.len(),
        preset.samples.len(),
        preset.templates.len(),
    ])?;
    check_counts(
        preset
            .properties
            .iter()
            .map(|property| property.options.len()),
    )?;
    let mut factory = Factory {
        new_id: &mut Uuid::new_v4,
        now: Timestamp::now().into(),
    };
    let built = preset.build(
        &VaultSchema::default(),
        &PropertyTypes::default(),
        &mut factory,
    )?;
    let settings = patch_frontmatter("", &[built.config.change()])?.apply("");
    let mut files = vec![(preset.name.clone(), settings)];
    for sample in &preset.samples {
        FileName::parse(&format!("{}.md", sample.title))?;
        let changes = sample
            .properties
            .iter()
            .map(|(key, value)| PropertyChange::Set {
                key: key.to_owned(),
                value: value.clone(),
            });
        let mut text = patch_frontmatter("", &changes.collect::<Vec<_>>())?.apply("");
        text.push_str(&sample.body);
        files.push((sample.title.clone(), text));
    }
    Ok(files)
}

/// Fields of another type count as absent, as in the TypeScript apps.
fn note(fields: &Map<String, Value>, body: String) -> Result<NewTemplate, BundleError> {
    let text = |key: &str| fields.get(key).and_then(Value::as_str);
    let name = text("name")
        .filter(|name| !name.trim().is_empty())
        .ok_or(BundleError::NoName)?;
    let custom_placeholders = fields.get("customPlaceholders").map(custom_values);
    Ok(NewTemplate {
        name: name.to_owned(),
        description: text("description").unwrap_or_default().to_owned(),
        body,
        target_folder_pattern: text("targetFolderPattern").unwrap_or_default().to_owned(),
        file_name_pattern: Some(
            text("fileNamePattern")
                .unwrap_or("{{ note.title }}")
                .to_owned(),
        ),
        custom_placeholders: Some(custom_placeholders.transpose()?.unwrap_or_default()),
        ask_name: Some(
            fields
                .get("askName")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        ),
    })
}

fn custom_values(values: &Value) -> Result<IndexMap<String, String>, BundleError> {
    let values = values.as_object().ok_or(BundleError::CustomValue)?;
    let value = |(name, expression): (&String, &Value)| {
        let expression = expression.as_str().filter(|_| !name.trim().is_empty())?;
        Some((name.clone(), expression.to_owned()))
    };
    let values: Option<_> = values.iter().map(value).collect();
    values.ok_or(BundleError::CustomValue)
}
