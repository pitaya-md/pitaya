use std::{fs, io, path::Path};

use serde_json::{Map, Value};
use vault::{StatePath, Vault, VaultPath};

use crate::{Error, Result, value::Stored};

/// Typed settings and the JSON object that stores them.
pub trait SettingsFile: Clone + Default + PartialEq {
    /// What is missing or invalid has its default.
    fn read(stored: &Map<String, Value>) -> Self;

    /// Stores what differs from `before` and leaves everything else as it is.
    fn write_changes(&self, before: &Self, stored: &mut Map<String, Value>);

    /// Changes what is stored and returns the settings after that.
    fn change(stored: &mut Map<String, Value>, change: impl FnOnce(&mut Self)) -> Self {
        let before = Self::read(stored);
        let mut after = before.clone();
        change(&mut after);
        after.write_changes(&before, stored);
        after
    }
}

/// A settings file in the `.pitaya` folder of a vault.
///
/// A file that is not a JSON object is an error and stays as it is. Both `load` and `update` read
/// from the disk, so call them from a background task.
pub trait VaultFile: SettingsFile {
    const NAME: &str;

    fn load(vault: &Vault) -> Result<Self> {
        let stored: Option<Map<_, _>> = vault.read_state(&StatePath::parse(Self::NAME)?)?;
        Ok(stored.as_ref().map(Self::read).unwrap_or_default())
    }

    /// Reads the file from the folder of a vault that is not open. Blocks too.
    fn peek(root: &Path) -> Result<Self> {
        let location = root.join(StatePath::parse(Self::NAME)?.as_vault_path().as_str());
        Ok(Self::read(&read_object(&location)?))
    }

    /// Changes the file and returns the settings after that. `change` runs again when another
    /// program wrote the file meanwhile.
    fn update(vault: &Vault, change: impl Fn(&mut Self)) -> Result<Self> {
        let path = StatePath::parse(Self::NAME)?;
        let update = |stored: &mut Map<_, _>| Self::change(stored, &change);
        Ok(vault.update_state(&path, update)?)
    }

    /// Whether the file may be different after a change of `paths`, where a folder stands for
    /// everything in it.
    fn is_among(paths: &[VaultPath]) -> bool {
        StatePath::parse(Self::NAME).is_ok_and(|file| {
            paths
                .iter()
                .any(|path| file.as_vault_path().is_within(path))
        })
    }
}

/// The object in a JSON file. A file that is not there holds nothing.
pub(crate) fn read_object(location: &Path) -> Result<Map<String, Value>> {
    match fs::read(location) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| Error::InvalidFile {
            location: location.to_owned(),
            source,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Map::new()),
        Err(source) => Err(Error::Io {
            location: location.to_owned(),
            source,
        }),
    }
}

pub(crate) fn read_key<T: Stored>(
    stored: &Map<String, Value>,
    section: &str,
    key: &str,
) -> Option<T> {
    T::read(stored.get(section)?.get(key)?)
}

pub(crate) fn write_key(
    stored: &mut Map<String, Value>,
    section: &str,
    key: &str,
    value: &impl Stored,
) {
    object_at(stored, section).insert(key.to_owned(), value.write());
}

/// The object at `key`, which takes the place of a value of another kind.
pub(crate) fn object_at<'a>(
    stored: &'a mut Map<String, Value>,
    key: &str,
) -> &'a mut Map<String, Value> {
    let value = stored.entry(key).or_insert(Value::Null);
    if !value.is_object() {
        *value = Value::Object(Map::new());
    }
    match value {
        Value::Object(object) => object,
        _ => unreachable!("the value was made an object"),
    }
}
