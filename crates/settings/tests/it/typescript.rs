//! Compares the crate with what the TypeScript apps do, as `fixtures/settings` records it.

use pretty_assertions::assert_eq;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use settings::{DeviceSettings, Overrides, SettingsFile, Shortcut, VaultSettings};

#[derive(Deserialize)]
struct Values {
    values: Vec<Value>,
    keys: Vec<Key>,
    files: Vec<File>,
}

#[derive(Deserialize)]
struct Key {
    file: String,
    section: String,
    key: String,
    default: Value,
    accepted: Vec<Value>,
}

/// The desktop app has text of its own size as long as nobody chooses another.
fn own_default(key: &str) -> Option<Value> {
    match key {
        "uiFontSize" => Some(json!(13)),
        "lineHeight" => Some(json!(1.57)),
        _ => None,
    }
}

#[derive(Deserialize)]
struct File {
    file: String,
    stored: Value,
    read: Value,
}

fn values() -> Values {
    let mut values: Values =
        serde_json::from_str(include_str!("../../../../fixtures/settings/values.json")).unwrap();
    for key in &mut values.keys {
        let Some(own) = own_default(&key.key) else {
            continue;
        };
        let theirs = std::mem::replace(&mut key.default, own.clone());
        for file in &mut values.files {
            if let Some(read) = file.read[&key.section].get_mut(&key.key)
                && *read == theirs
            {
                *read = own.clone();
            }
        }
    }
    values
}

/// What has to be stored to get from the first settings to the second.
fn difference<T: SettingsFile>(from: &Value, to: &Value) -> Value {
    let read = |stored: &Value| T::read(&stored.as_object().cloned().unwrap_or_default());
    let mut stored = Map::new();
    read(to).write_changes(&read(from), &mut stored);
    Value::Object(stored)
}

fn difference_in(file: &str) -> fn(&Value, &Value) -> Value {
    match file {
        "vault" => difference::<VaultSettings>,
        "device" => difference::<DeviceSettings>,
        other => panic!("no file {other}"),
    }
}

#[test]
fn reads_every_value_as_typescript_does() {
    let Values { values, keys, .. } = values();
    for key in keys {
        let difference = difference_in(&key.file);
        let stored = |value: &Value| json!({ &key.section: { &key.key: value } });
        let nothing = json!({});
        for value in &values {
            let is_change = key.accepted.contains(value) && *value != key.default;
            let expected = if is_change {
                stored(value)
            } else {
                nothing.clone()
            };
            assert_eq!(difference(&nothing, &stored(value)), expected);
            if is_change {
                assert_eq!(difference(&stored(value), &nothing), stored(&key.default));
            }
        }
        let has_other = key.accepted.iter().any(|value| *value != key.default);
        assert!(has_other, "the default of {} is not checked", key.key);
    }
}

#[test]
fn knows_the_same_keys() {
    for (file, known) in [
        ("vault", VaultSettings::KEYS),
        ("device", DeviceSettings::KEYS),
    ] {
        let keys = values().keys.into_iter().filter(|key| key.file == file);
        let mut keys: Vec<_> = keys
            .map(|key| format!("{}.{}", key.section, key.key))
            .collect();
        let mut known = known.to_vec();
        keys.sort_unstable();
        known.sort_unstable();
        assert_eq!(known, keys);
    }
}

#[test]
fn reads_damaged_files_as_typescript_does() {
    for File { file, stored, read } in values().files {
        let difference = difference_in(&file);
        assert_eq!(difference(&read, &stored), json!({}), "{stored}");
        assert_eq!(difference(&stored, &read), json!({}), "{stored}");
    }
}

#[derive(Deserialize)]
struct TypeScriptHotkeys {
    shortcuts: Vec<Parsed>,
    overrides: Vec<StoredOverrides>,
}

#[derive(Deserialize)]
struct Parsed {
    text: String,
    parsed: Keys,
}

#[derive(Debug, PartialEq, Deserialize)]
struct Keys {
    r#mod: bool,
    shift: bool,
    alt: bool,
    ctrl: bool,
    meta: bool,
    key: String,
}

#[derive(Deserialize)]
struct StoredOverrides {
    stored: Value,
    read: Map<String, Value>,
}

fn hotkeys() -> TypeScriptHotkeys {
    serde_json::from_str(include_str!("../../../../fixtures/settings/hotkeys.json")).unwrap()
}

#[test]
fn parses_shortcuts_as_typescript_does() {
    for Parsed { text, parsed } in hotkeys().shortcuts {
        let shortcut = Shortcut::parse(&text);
        let is_usable = !parsed.key.is_empty() && !parsed.key.contains(' ');
        assert_eq!(shortcut.is_some(), is_usable, "{text:?}");
        if let Some(shortcut) = shortcut {
            let keys = Keys {
                r#mod: shortcut.main,
                shift: shortcut.shift,
                alt: shortcut.alt,
                ctrl: shortcut.control,
                meta: shortcut.meta,
                key: shortcut.key().to_owned(),
            };
            assert_eq!(keys, parsed, "{text:?}");
            assert_eq!(Shortcut::parse(&shortcut.to_string()), Some(shortcut));
        }
    }
}

#[test]
fn reads_overrides_as_typescript_does() {
    for StoredOverrides { stored, read } in hotkeys().overrides {
        let stored = stored.as_object().cloned().unwrap_or_default();
        let overrides = Overrides::read(&stored);
        assert_eq!(overrides, Overrides::read(&read));
        for id in stored.keys() {
            assert_eq!(overrides.get(id).is_some(), read.contains_key(id), "{id}");
        }
    }
}
