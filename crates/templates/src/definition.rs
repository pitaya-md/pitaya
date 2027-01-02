use std::collections::BTreeSet;

use indexmap::IndexMap;
use language::tr;
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::{Number, Value};

const VERSION: u64 = 1;

/// A template as `.pitaya/templates/manifest.json` describes it. Its text is in a file of its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Template {
    #[serde(deserialize_with = "filled")]
    pub id: String,
    #[serde(deserialize_with = "filled")]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The file with the text, from the folder of the templates.
    #[serde(deserialize_with = "body_path")]
    pub body_path: String,
    /// Where new notes go. It can have values, and is empty for the root of the vault.
    #[serde(default)]
    pub target_folder_pattern: String,
    #[serde(default = "note_title")]
    pub file_name_pattern: String,
    /// The expressions of the values that only this template has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "custom_values")]
    pub custom_placeholders: Option<IndexMap<String, String>>,
    /// Whether to ask for the name of a new note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[serde(deserialize_with = "flag")]
    pub ask_name: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<Remote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_at: Option<String>,
    #[serde(deserialize_with = "filled")]
    pub created_at: String,
    #[serde(deserialize_with = "filled")]
    pub updated_at: String,
}

/// Where a template comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Origin {
    Vault,
    /// Shared by the team. The server has it, and the vault does not.
    Team,
    Link,
    Market,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Remote {
    #[serde(deserialize_with = "filled")]
    pub id: String,
    pub version: Number,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shared_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

/// The list of the templates of a vault. Every one is valid, and no two have the same id.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawManifest")]
pub(crate) struct Manifest {
    version: u64,
    pub templates: Vec<Template>,
}

#[derive(Deserialize)]
struct RawManifest {
    version: Number,
    templates: Vec<Template>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ManifestError {
    #[error("{}", tr!("the list of templates has version {found}, expected {VERSION}", found = .0))]
    Version(Number),
    #[error("{}", tr!("two templates have the id \"{id}\"", id = .0))]
    DuplicateId(String),
}

impl Default for Manifest {
    fn default() -> Self {
        Self {
            version: VERSION,
            templates: Vec::new(),
        }
    }
}

impl TryFrom<RawManifest> for Manifest {
    type Error = ManifestError;

    fn try_from(raw: RawManifest) -> Result<Self, ManifestError> {
        if raw.version.as_f64() != Some(VERSION as f64) {
            return Err(ManifestError::Version(raw.version));
        }
        let mut ids = BTreeSet::new();
        for template in &raw.templates {
            if !ids.insert(&template.id) {
                return Err(ManifestError::DuplicateId(template.id.clone()));
            }
        }
        Ok(Self {
            version: VERSION,
            templates: raw.templates,
        })
    }
}

fn note_title() -> String {
    "{{ note.title }}".to_owned()
}

fn filled<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let text = String::deserialize(deserializer)?;
    if text.trim().is_empty() {
        return Err(D::Error::custom(tr!("a field of a template is empty")));
    }
    Ok(text)
}

/// The path stays in the folder of the templates.
fn body_path<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let path = String::deserialize(deserializer)?;
    let path = path.trim().replace('\\', "/");
    let parts = path
        .split('/')
        .filter(|part| !part.is_empty() && *part != ".");
    let parts: Vec<_> = parts.collect();
    let has_drive =
        matches!(path.as_bytes(), [drive, b':', b'/', ..] if drive.is_ascii_alphabetic());
    if parts.is_empty() || parts.contains(&"..") || path.starts_with('/') || has_drive {
        return Err(D::Error::custom(tr!(
            "the path of a template leaves its folder"
        )));
    }
    Ok(parts.join("/"))
}

fn custom_values<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<IndexMap<String, String>>, D::Error> {
    let values = Option::<IndexMap<String, String>>::deserialize(deserializer)?;
    if values
        .iter()
        .flat_map(|values| values.keys())
        .any(|name| name.trim().is_empty())
    {
        return Err(D::Error::custom(tr!("a custom value has no name")));
    }
    Ok(values)
}

/// Anything but a boolean counts as absent, as in the TypeScript apps.
fn flag<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<bool>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_bool())
}
