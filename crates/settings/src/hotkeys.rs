use std::{slice, sync::Arc};

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::{
    file::{SettingsFile, VaultFile, object_at},
    shortcut::Shortcut,
};

/// Where a shortcut works.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    #[default]
    Global,
    /// In a note and the bars over it.
    Note,
    /// In the text of a note.
    Editor,
    /// In the file tree.
    FileTree,
    /// In the search of the sidebar.
    Search,
}

impl Scope {
    /// Whether there is a place where shortcuts of both scopes work.
    pub fn overlaps(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Global, _)
                | (_, Self::Global)
                | (Self::Note, Self::Editor)
                | (Self::Editor, Self::Note)
        ) || self == other
    }
}

/// A command as the shortcuts see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hotkey {
    /// The same on every platform and in every version, such as `file.new`.
    pub id: Arc<str>,
    pub scope: Scope,
    /// Each one runs the command. Its shortcuts are pressed one after the other.
    pub defaults: Vec<Vec<Shortcut>>,
}

/// What the user wants instead of the default shortcuts of a command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Assignment {
    #[default]
    Default,
    Nothing,
    Keys(Shortcut),
}

/// What `hotkeys.json` says about one command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Override {
    pub keys: Assignment,
    /// Turns the shortcuts of the command off without forgetting them.
    pub enabled: Option<bool>,
}

/// `.pitaya/hotkeys.json`: the shortcuts that the user changed, by the id of the command. It also
/// keeps those of commands that are not there now, such as the ones of a plugin that is off.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Overrides(IndexMap<Arc<str>, Override>);

impl Overrides {
    pub fn get(&self, id: &str) -> Option<&Override> {
        self.0.get(id)
    }

    /// The shortcuts that run a command now.
    pub fn keys<'a>(&'a self, hotkey: &'a Hotkey) -> Vec<&'a [Shortcut]> {
        let changed = self.get(&hotkey.id);
        if changed.is_some_and(|changed| changed.enabled == Some(false)) {
            return Vec::new();
        }
        match changed.map(|changed| &changed.keys) {
            None | Some(Assignment::Default) => hotkey.defaults.iter().map(Vec::as_slice).collect(),
            Some(Assignment::Nothing) => Vec::new(),
            Some(Assignment::Keys(shortcut)) => vec![slice::from_ref(shortcut)],
        }
    }

    /// Gives a command another shortcut, or none.
    pub fn assign(&mut self, hotkey: &Hotkey, shortcut: Option<Shortcut>) {
        let is_default = match (&shortcut, hotkey.defaults.as_slice()) {
            (None, []) => true,
            (Some(shortcut), [only]) => only.as_slice() == slice::from_ref(shortcut),
            _ => false,
        };
        if is_default {
            return self.reset(&hotkey.id);
        }
        let keys = shortcut.map_or(Assignment::Nothing, Assignment::Keys);
        let enabled = Some(true);
        self.0.insert(hotkey.id.clone(), Override { keys, enabled });
    }

    pub fn reset(&mut self, id: &str) {
        self.0.shift_remove(id);
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The other commands that `shortcuts` would also run, or whose own shortcuts begin with them.
    pub fn conflicts<'a>(
        &'a self,
        shortcuts: &'a [Shortcut],
        hotkey: &'a Hotkey,
        others: impl IntoIterator<Item = &'a Hotkey>,
    ) -> impl Iterator<Item = &'a Hotkey> {
        others.into_iter().filter(move |other| {
            other.id != hotkey.id
                && other.scope.overlaps(hotkey.scope)
                && self
                    .keys(other)
                    .iter()
                    .any(|taken| taken.starts_with(shortcuts) || shortcuts.starts_with(taken))
        })
    }
}

const KEYS: &str = "keys";
const ENABLED: &str = "enabled";

impl Override {
    fn read(stored: &Value) -> Option<Self> {
        let stored = stored.as_object()?;
        let keys = match stored.get(KEYS).and_then(Value::as_str) {
            None => Assignment::Default,
            Some(text) if text.trim().is_empty() => Assignment::Nothing,
            Some(text) => Shortcut::parse(text).map_or(Assignment::Default, Assignment::Keys),
        };
        let read = Self {
            keys,
            enabled: stored.get(ENABLED).and_then(Value::as_bool),
        };
        (read != Self::default()).then_some(read)
    }
}

impl SettingsFile for Overrides {
    fn read(stored: &Map<String, Value>) -> Self {
        let overrides = stored
            .iter()
            .filter_map(|(id, stored)| Some((id.as_str().into(), Override::read(stored)?)));
        Self(overrides.collect())
    }

    fn write_changes(&self, before: &Self, stored: &mut Map<String, Value>) {
        for id in before.0.keys().filter(|id| !self.0.contains_key(*id)) {
            stored.shift_remove(&**id);
        }
        let unchanged = Override::default();
        for (id, after) in &self.0 {
            let before = before.get(id).unwrap_or(&unchanged);
            if after == before {
                continue;
            }
            let stored = object_at(stored, id);
            if after.keys != before.keys {
                let keys = match &after.keys {
                    Assignment::Default => None,
                    Assignment::Nothing => Some(String::new()),
                    Assignment::Keys(shortcut) => Some(shortcut.to_string()),
                };
                put(stored, KEYS, keys);
            }
            if after.enabled != before.enabled {
                put(stored, ENABLED, after.enabled);
            }
        }
    }
}

fn put(stored: &mut Map<String, Value>, key: &str, value: Option<impl Into<Value>>) {
    match value {
        Some(value) => {
            stored.insert(key.to_owned(), value.into());
        }
        None => {
            stored.shift_remove(key);
        }
    }
}

impl VaultFile for Overrides {
    const NAME: &str = "hotkeys.json";
}
