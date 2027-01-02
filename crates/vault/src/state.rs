use language::tr;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Serializer, Value, ser::PrettyFormatter};
use thiserror::Error;

use crate::{
    Error, Result, Vault, VaultEvent,
    inner::Known,
    lookup,
    note::Revision,
    path::{CONFIG_FOLDER, PathError, VaultPath},
    scan::HiddenNames,
    snapshot::FileStamp,
    staging::Replaced,
};

pub(crate) const STAGING_FOLDER: &str = "staging";
pub(crate) const GUESTS_FOLDER: &str = "guests";
pub(crate) const WRITES_LOCK: &str = "writes.lock";
pub(crate) const LOCK_FILE: &str = "vault.lock";

type ConfigFiles = (Vec<(VaultPath, FileStamp)>, Vec<PathBuf>);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StatePath(VaultPath);

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum StatePathError {
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("{}", tr!("{path:?} is not a JSON file", path = .0))]
    NotJson(VaultPath),
    #[error("{}", tr!("{path:?} is managed by the vault itself", path = .0))]
    Reserved(VaultPath),
}

impl StatePath {
    pub fn parse(relative: &str) -> Result<Self, StatePathError> {
        Self::new(config_folder().resolve(VaultPath::parse(relative)?.as_str())?)
    }

    fn new(path: VaultPath) -> Result<Self, StatePathError> {
        if !path
            .split_extension()
            .1
            .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        {
            return Err(StatePathError::NotJson(path));
        }
        if !path.is_config() || is_vault_owned(&path) {
            return Err(StatePathError::Reserved(path));
        }
        Ok(Self(path))
    }

    pub fn as_vault_path(&self) -> &VaultPath {
        &self.0
    }
}

impl Vault {
    pub fn read_state<T: DeserializeOwned>(&self, path: &StatePath) -> Result<Option<T>> {
        self.read_json(&path.0)
    }

    /// Changes a state file, starting from the default when it does not exist. Fields that `T` does
    /// not know keep their value. `update` runs again when another program changed the file
    /// meanwhile. A file that does not parse is an error and stays as it is.
    pub fn update_state<T, R>(&self, path: &StatePath, update: impl FnMut(&mut T) -> R) -> Result<R>
    where
        T: Serialize + DeserializeOwned + Default,
    {
        self.update_json(&path.0, Some(T::default), update)
    }

    /// The state files directly in `folder`, in no order. Empty when the folder does not exist.
    pub fn state_files(&self, folder: &VaultPath) -> Result<Vec<StatePath>> {
        let location = self.inner.locate(folder)?.location;
        let failed = |error| Error::io(&location, error);
        let entries = match fs::read_dir(&location) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries.map_err(failed)?,
        };
        let mut files = Vec::new();
        for entry in entries {
            let name = entry.map_err(failed)?.file_name();
            let path = name
                .to_str()
                .and_then(|name| folder.descendant_on_disk(name));
            files.extend(path.and_then(|path| StatePath::new(path).ok()));
        }
        Ok(files)
    }

    /// Reports a change of a file in `.pitaya/` that this process made for another device. Its own
    /// changes are not reported, because whoever makes one knows of it.
    pub fn report_config(&self, path: &VaultPath) {
        self.inner
            .send(VaultEvent::ConfigChanged(vec![path.clone()]));
    }

    /// The files below `folder`, which is in `.pitaya/`, at any depth and in no order. Empty when the
    /// folder does not exist.
    pub fn config_files(&self, folder: &VaultPath) -> Result<Vec<(VaultPath, FileStamp)>> {
        Ok(self.walk_config(folder)?.0)
    }

    /// Where on disk [`Vault::config_files`] finds something that it leaves out: links, special
    /// files, and names that no path of a vault can have.
    pub fn uncommon_config_files(&self, folder: &VaultPath) -> Result<Vec<PathBuf>> {
        Ok(self.walk_config(folder)?.1)
    }

    fn walk_config(&self, folder: &VaultPath) -> Result<ConfigFiles> {
        let mut files = Vec::new();
        let mut uncommon = Vec::new();
        let mut folders = vec![folder.clone()];
        while let Some(folder) = folders.pop() {
            let location = self.inner.locate(&folder)?.location;
            let failed = |error| Error::io(&location, error);
            let entries = match fs::read_dir(&location) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                entries => entries.map_err(failed)?,
            };
            for entry in entries {
                let entry = entry.map_err(failed)?;
                let kind = entry.file_type().map_err(failed)?;
                let Some(path) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| folder.descendant_on_disk(name))
                    .filter(|path| territory(path, HiddenNames::LeftOut) == Territory::Config)
                else {
                    uncommon.push(entry.path());
                    continue;
                };
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() {
                    let stamp = FileStamp::new(&entry.metadata().map_err(failed)?);
                    files.push((path, stamp));
                } else {
                    uncommon.push(entry.path());
                }
            }
        }
        Ok((files, uncommon))
    }

    /// Deletes a state file for good. Does nothing when it does not exist.
    pub fn remove_state(&self, path: &StatePath) -> Result<()> {
        let inner = &self.inner;
        let _claim = inner.locks.acquire([inner.key(&path.0)]);
        let location = inner.locate(&path.0)?.location;
        match fs::remove_file(&location) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                Err(Error::at(&path.0, &location, error))
            }
            _ => {
                inner.remember(&path.0, Known::Absent);
                Ok(())
            }
        }
    }

    pub(crate) fn read_json<T: DeserializeOwned>(&self, path: &VaultPath) -> Result<Option<T>> {
        parse_file(&self.inner.locate(path)?.location, path)
    }

    pub(crate) fn update_json<T, R>(
        &self,
        path: &VaultPath,
        default: Option<fn() -> T>,
        mut update: impl FnMut(&mut T) -> R,
    ) -> Result<R>
    where
        T: Serialize + DeserializeOwned,
    {
        let inner = &self.inner;
        let _claim = inner.locks.acquire([inner.key(path)]);
        let location = inner.locate(path)?.location;
        let failed = |error| Error::io(&location, error);
        loop {
            let bytes = match lookup::read(&location) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(failed(error)),
            };
            let Some(bytes) = bytes else {
                let default = default.ok_or_else(|| Error::NotFound(path.clone()))?;
                let mut state = default();
                let result = update(&mut state);
                let staged = to_json(&state)
                    .map(|bytes| inner.staging.new_file(&bytes))
                    .map_err(|source| invalid(path, source))?
                    .map_err(failed)?;
                let revision = staged.revision();
                if let Some(folder) = path.parent() {
                    inner.create_folders(&folder)?;
                }
                match staged.place(&location) {
                    Ok(()) => {
                        inner.remember(path, Known::File(revision));
                        return Ok(result);
                    }
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => return Err(failed(error)),
                }
            };

            let (merged, result) =
                merged(&bytes, &mut update).map_err(|source| invalid(path, source))?;
            let Some(merged) = merged else {
                return Ok(result);
            };
            let staged = inner
                .staging
                .new_version(&location, &merged)
                .map_err(failed)?;
            let revision = staged.revision();
            if let Replaced::Done = staged
                .replace(&location, Revision::of(&bytes))
                .map_err(failed)?
            {
                inner.remember(path, Known::File(revision));
                return Ok(result);
            }
        }
    }
}

/// Reads a state file of a vault without opening the vault.
pub fn read_state_of<T: DeserializeOwned>(
    vault_folder: &Path,
    path: &StatePath,
) -> Result<Option<T>> {
    parse_file(&vault_folder.join(path.0.as_str()), &path.0)
}

pub(crate) fn parse_file<T: DeserializeOwned>(
    location: &Path,
    path: &VaultPath,
) -> Result<Option<T>> {
    match lookup::read(location) {
        Ok(bytes) => from_json(&bytes)
            .map(Some)
            .map_err(|source| invalid(path, source)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(Error::io(location, error)),
    }
}

fn invalid(path: &VaultPath, source: serde_json::Error) -> Error {
    Error::InvalidState {
        path: path.clone(),
        source,
    }
}

fn merged<T, R>(
    bytes: &[u8],
    update: impl FnOnce(&mut T) -> R,
) -> serde_json::Result<(Option<Vec<u8>>, R)>
where
    T: Serialize + DeserializeOwned,
{
    let mut stored: Value = from_json(bytes)?;
    let mut state = T::deserialize(&stored)?;
    let before = serde_json::to_value(&state)?;
    let result = update(&mut state);
    let after = serde_json::to_value(&state)?;
    if before == after {
        return Ok((None, result));
    }
    merge_changes(&mut stored, &before, after);
    Ok((Some(to_json(&stored)?), result))
}

/// JavaScript can cut a string in the middle of a character and writes the half of it as an escape,
/// which is no text in Rust. Such a half becomes a replacement character.
fn from_json<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    serde_json::from_slice(bytes).or_else(|error| {
        let whole = without_half_characters(bytes).ok_or(error)?;
        serde_json::from_slice(&whole)
    })
}

/// `None` when there are no halves.
fn without_half_characters(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut whole = bytes.to_vec();
    let mut place = 0;
    while place < whole.len() {
        if whole[place] != b'\\' {
            place += 1;
            continue;
        }
        let Some(unit) = utf16_escape(&whole[place..]) else {
            place += 2;
            continue;
        };
        let is_low = |unit| matches!(unit, Some(0xDC00..=0xDFFF));
        match unit {
            0xD800..=0xDBFF if is_low(utf16_escape(&whole[place + 6..])) => place += 12,
            0xD800..=0xDFFF => {
                whole[place + 2..place + 6].copy_from_slice(b"fffd");
                place += 6;
            }
            _ => place += 6,
        }
    }
    (whole != bytes).then_some(whole)
}

/// The code unit of an escape such as `\ud83d` at the start of `text`.
fn utf16_escape(text: &[u8]) -> Option<u16> {
    let digits = text.strip_prefix(b"\\u")?.get(..4)?;
    u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
}

/// Indents with tabs, as the TypeScript apps do.
fn to_json(value: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let formatter = PrettyFormatter::with_indent(b"\t");
    value.serialize(&mut Serializer::with_formatter(&mut bytes, formatter))?;
    Ok(bytes)
}

pub(crate) fn config_folder() -> VaultPath {
    VaultPath::root().child(CONFIG_FOLDER)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Territory {
    Indexed,
    Config,
    Ignored,
}

pub(crate) fn territory(path: &VaultPath, hidden: HiddenNames) -> Territory {
    if path.components().all(|name| hidden.is_visible(name)) {
        return Territory::Indexed;
    }
    let mut components = path.components();
    let is_config = components.next() == Some(CONFIG_FOLDER);
    let feature = components.next().unwrap_or_default();
    let is_device_data = matches!(feature, "history" | "plugin-data");
    if !is_config || feature.is_empty() || is_bookkeeping(feature) || is_device_data {
        return Territory::Ignored;
    }
    Territory::Config
}

pub(crate) fn is_vault_owned(path: &VaultPath) -> bool {
    let folded = path.as_str().to_ascii_lowercase();
    let mut components = folded.split('/');
    if components.next() != Some(CONFIG_FOLDER) {
        return false;
    }
    match (components.next(), components.next()) {
        (None | Some("vault.json"), _) | (Some("cache"), None) => true,
        (Some("cache"), Some(name)) => matches!(
            name,
            STAGING_FOLDER | GUESTS_FOLDER | "guests.lock" | WRITES_LOCK | LOCK_FILE
        ),
        (Some(feature), _) => is_bookkeeping(feature),
    }
}

fn is_bookkeeping(feature: &str) -> bool {
    matches!(feature, "cache" | "recovered" | "trash") || feature.starts_with("sync.db")
}

pub(crate) fn merge_changes(stored: &mut Value, before: &Value, after: Value) {
    if *before == after {
        return;
    }
    match (stored, before, after) {
        (Value::Object(stored), Value::Object(before), Value::Object(after)) => {
            merge_objects(stored, before, after);
        }
        (Value::Array(stored), Value::Array(before), Value::Array(after))
            if stored.len() == before.len() =>
        {
            merge_arrays(stored, before, after);
        }
        (stored, _, after) => *stored = after,
    }
}

fn merge_objects(
    stored: &mut Map<String, Value>,
    before: &Map<String, Value>,
    after: Map<String, Value>,
) {
    for key in before.keys().filter(|key| !after.contains_key(*key)) {
        stored.shift_remove(key);
    }
    for (key, value) in after {
        match (stored.get_mut(&key), before.get(&key)) {
            (Some(stored), Some(before)) => merge_changes(stored, before, value),
            (None, Some(before)) if *before == value => {}
            _ => {
                stored.insert(key, value);
            }
        }
    }
}

/// Keeps the stored form of the elements around the edited stretch, so inserting or removing one
/// element does not strip unknown fields from the others.
fn merge_arrays(stored: &mut Vec<Value>, before: &[Value], after: Vec<Value>) {
    let shorter = before.len().min(after.len());
    let prefix = before
        .iter()
        .zip(&after)
        .take_while(|(before, after)| before == after)
        .count();
    let suffix = before
        .iter()
        .rev()
        .zip(after.iter().rev())
        .take(shorter - prefix)
        .take_while(|(before, after)| before == after)
        .count();

    let edited_before = prefix..before.len() - suffix;
    let edited_after = after.len() - suffix - prefix;
    let mut edited: Vec<Value> = after.into_iter().skip(prefix).take(edited_after).collect();
    if edited.len() == edited_before.len() {
        let stored = &mut stored[edited_before.clone()];
        for ((stored, before), after) in stored
            .iter_mut()
            .zip(&before[edited_before])
            .zip(edited.drain(..))
        {
            merge_changes(stored, before, after);
        }
    } else {
        stored.splice(edited_before, edited);
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn merged(mut stored: Value, before: &Value, after: Value) -> Value {
        merge_changes(&mut stored, before, after);
        stored
    }

    #[test]
    fn unknown_fields_survive_at_any_depth() {
        assert_eq!(
            merged(
                json!({"future": 1, "panel": {"width": 10, "future": true}, "old": 1}),
                &json!({"panel": {"width": 10}, "old": 1, "added": null}),
                json!({"panel": {"width": 20}, "added": 3}),
            ),
            json!({"future": 1, "panel": {"width": 20, "future": true}, "added": 3})
        );
    }

    #[test]
    fn unknown_fields_survive_in_array_elements() {
        let stored = json!([{"id": 1, "x": 1}, {"id": 2, "x": 2}, {"id": 3, "x": 3}]);
        let before = json!([{"id": 1}, {"id": 2}, {"id": 3}]);
        assert_eq!(
            merged(stored.clone(), &before, json!([{"id": 1}, {"id": 3}])),
            json!([{"id": 1, "x": 1}, {"id": 3, "x": 3}])
        );
        assert_eq!(
            merged(
                stored.clone(),
                &before,
                json!([{"id": 0}, {"id": 1}, {"id": 2}, {"id": 3}])
            ),
            json!([{"id": 0}, {"id": 1, "x": 1}, {"id": 2, "x": 2}, {"id": 3, "x": 3}])
        );
        assert_eq!(
            merged(stored, &before, json!([{"id": 1}, {"id": 9}, {"id": 3}])),
            json!([{"id": 1, "x": 1}, {"id": 9, "x": 2}, {"id": 3, "x": 3}])
        );
    }

    #[test]
    fn defaults_are_not_written_until_they_change() {
        let before = json!({"theme": "dark", "size": 12});
        assert_eq!(
            merged(
                json!({"theme": "dark"}),
                &before,
                json!({"theme": "light", "size": 12})
            ),
            json!({"theme": "light"})
        );
    }

    #[test]
    fn half_characters_do_not_make_a_file_unreadable() {
        let text = br#"{"a":"\ud83d\ude00 \\ud83d","b":"\ude00 x \ud83d"}"#;
        let value: Value = from_json(text).unwrap();
        let expected = json!({"a": "\u{1f600} \\ud83d", "b": "\u{fffd} x \u{fffd}"});
        assert_eq!(value, expected);
        assert!(from_json::<Value>(br#"{"a": "\ud83d"#).is_err());
    }

    #[test]
    fn state_paths_stay_inside_the_config_folder() {
        assert_eq!(
            StatePath::parse("schema/properties.json")
                .unwrap()
                .as_vault_path()
                .as_str(),
            ".pitaya/schema/properties.json"
        );
        assert!(StatePath::parse("cache/notes-index.json").is_ok());
        for raw in [
            "../note.json",
            "/etc/x.json",
            "inbox.md",
            "vault.json",
            "VAULT.JSON",
            "trash/1.json",
            "cache/staging/1.json",
        ] {
            assert!(StatePath::parse(raw).is_err(), "{raw}");
        }
    }

    #[test]
    fn territories() {
        for (raw, expected) in [
            ("a/b.md", Territory::Indexed),
            ("a/.hidden/b.md", Territory::Ignored),
            (".git/index", Territory::Ignored),
            ("node_modules/x.md", Territory::Ignored),
            (".pitaya", Territory::Ignored),
            (".pitaya/app.json", Territory::Config),
            (".pitaya/themes/x/theme.css", Territory::Config),
            (".pitaya/cache/notes-index.json", Territory::Ignored),
            (".pitaya/history/index.json", Territory::Ignored),
            (".pitaya/plugin-data/x/storage.json", Territory::Ignored),
            (".pitaya/recovered/1", Territory::Ignored),
            (".pitaya/sync.db-wal", Territory::Ignored),
        ] {
            assert_eq!(
                territory(&VaultPath::parse(raw).unwrap(), HiddenNames::LeftOut),
                expected,
                "{raw}"
            );
        }
    }
}
