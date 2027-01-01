use std::{fs, io, path::Path};

use serde_json::{Map, Value};

/// The files of `.obsidian` that matter here. A file that is missing or damaged is empty.
#[derive(Clone, Debug, Default)]
pub(crate) struct Config {
    pub app: Map<String, Value>,
    pub appearance: Map<String, Value>,
    pub daily_notes: Option<Map<String, Value>>,
    pub templates: Map<String, Value>,
    pub bookmarks: Vec<Value>,
    pub property_types: Map<String, Value>,
    pub graph: Map<String, Value>,
    /// By the id of the command.
    pub hotkeys: Map<String, Value>,
    core_plugins: Vec<String>,
    pub community_plugins: Vec<String>,
}

impl Config {
    pub fn read(folder: &Path) -> Self {
        let mut bookmarks = object(folder, "bookmarks.json").unwrap_or_default();
        let mut types = object(folder, "types.json").unwrap_or_default();
        Self {
            app: object(folder, "app.json").unwrap_or_default(),
            appearance: object(folder, "appearance.json").unwrap_or_default(),
            daily_notes: object(folder, "daily-notes.json"),
            templates: object(folder, "templates.json").unwrap_or_default(),
            bookmarks: match bookmarks.remove("items") {
                Some(Value::Array(items)) => items,
                _ => Vec::new(),
            },
            property_types: match types.remove("types") {
                Some(Value::Object(types)) => types,
                _ => Map::new(),
            },
            graph: object(folder, "graph.json").unwrap_or_default(),
            hotkeys: object(folder, "hotkeys.json").unwrap_or_default(),
            core_plugins: plugins(folder, "core-plugins.json"),
            community_plugins: plugins(folder, "community-plugins.json"),
        }
    }

    pub fn has_core_plugin(&self, id: &str) -> bool {
        self.core_plugins.iter().any(|plugin| plugin == id)
    }
}

/// The text under a key, unless it is blank.
pub(crate) fn text<'a>(file: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    let text = file.get(key)?.as_str()?.trim();
    (!text.is_empty()).then_some(text)
}

fn json(folder: &Path, name: &str) -> Option<Value> {
    let bytes = match fs::read(folder.join(name)) {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::warn!("could not read {name} of Obsidian: {error}");
            }
            return None;
        }
    };
    serde_json::from_slice(&bytes)
        .inspect_err(|error| log::warn!("{name} of Obsidian is damaged: {error}"))
        .ok()
}

pub(crate) fn object(folder: &Path, name: &str) -> Option<Map<String, Value>> {
    match json(folder, name)? {
        Value::Object(object) => Some(object),
        _ => None,
    }
}

/// A list of ids, or since Obsidian 1.8 an object that says which ids are on.
fn plugins(folder: &Path, name: &str) -> Vec<String> {
    match json(folder, name) {
        Some(Value::Array(ids)) => {
            let ids = ids.into_iter();
            ids.filter_map(|id| Some(id.as_str()?.to_owned())).collect()
        }
        Some(Value::Object(ids)) => {
            let on = ids.into_iter().filter(|(_, is_on)| is_on == true);
            on.map(|(id, _)| id).collect()
        }
        _ => Vec::new(),
    }
}
