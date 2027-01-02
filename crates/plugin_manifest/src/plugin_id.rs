use language::tr;
use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A plugin id that is safe as a folder name.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PluginId(Box<str>);

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("{}", tr!("\"{id}\" is not a valid plugin id", id = .0))]
pub struct InvalidPluginId(String);

impl PluginId {
    pub fn parse(id: &str) -> Result<Self, InvalidPluginId> {
        let valid = !id.is_empty()
            && !id.starts_with('.')
            && id
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || "-_.".contains(character));
        if valid {
            Ok(Self(id.into()))
        } else {
            Err(InvalidPluginId(id.to_owned()))
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl TryFrom<String> for PluginId {
    type Error = InvalidPluginId;

    fn try_from(id: String) -> Result<Self, InvalidPluginId> {
        Self::parse(&id)
    }
}

impl From<PluginId> for String {
    fn from(id: PluginId) -> Self {
        id.0.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_ids_are_folder_names() {
        assert!(PluginId::parse("obsidian-tasks-plugin").is_ok());
        for id in ["", "..", ".hidden", "a/b", "a b"] {
            assert!(PluginId::parse(id).is_err(), "{id}");
        }
    }
}
