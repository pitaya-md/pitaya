use std::{
    collections::HashMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use vault::VaultPath;

use crate::ImportError;

/// What an app brought into a vault before, and where that is now. Without it, the same notes would
/// come a second time. It is among the data of this computer, not in the vault.
#[derive(Debug, Default)]
pub struct Record {
    /// Absent where nothing can be kept.
    location: Option<PathBuf>,
    /// Which of the sources of one app, such as the place of another vault.
    source: String,
    folder: Option<VaultPath>,
    places: HashMap<String, VaultPath>,
}

/// A line of the file, which only grows.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Line {
    /// What follows is from `source`.
    Import {
        source: String,
        folder: VaultPath,
    },
    Came {
        key: String,
        path: VaultPath,
    },
    Moved {
        from: VaultPath,
        to: VaultPath,
    },
    /// It did not come after all.
    Failed {
        key: String,
    },
}

impl Record {
    /// Reads what came from `source`. Nothing did when there is no file.
    pub fn read(location: &Path, source: &str) -> Result<Self, ImportError> {
        let failed = |error| ImportError::read(location, error);
        let bytes = match fs::read(location) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(failed(error)),
            bytes => bytes.unwrap_or_default(),
        };
        let mut record = Self {
            location: Some(location.to_owned()),
            source: source.to_owned(),
            ..Self::default()
        };
        let mut is_own = false;
        for line in bytes.split(|byte| *byte == b'\n') {
            match serde_json::from_slice(line) {
                Ok(Line::Import { source, folder }) => {
                    is_own = source == record.source;
                    if is_own {
                        record.folder = Some(folder);
                    }
                }
                Ok(Line::Came { key, path }) if is_own => _ = record.places.insert(key, path),
                Ok(Line::Moved { from, to }) => {
                    let places = record.places.values_mut().chain(&mut record.folder);
                    places.for_each(|place| follow(place, &from, &to));
                }
                Ok(Line::Failed { key }) if is_own => _ = record.places.remove(&key),
                // The app can close in the middle of a line.
                Ok(Line::Came { .. } | Line::Failed { .. }) | Err(_) => {}
            }
        }
        Ok(record)
    }

    /// The folder that got the last import.
    pub fn folder(&self) -> Option<&VaultPath> {
        self.folder.as_ref()
    }

    pub(crate) fn place(&self, key: &str) -> Option<&VaultPath> {
        self.places.get(key)
    }

    pub(crate) fn begin(&self, folder: &VaultPath) -> Result<(), ImportError> {
        let (source, folder) = (self.source.clone(), folder.clone());
        self.append([Line::Import { source, folder }])
    }

    /// Says where files go right before they do, so that no end of the app makes them come twice.
    pub(crate) fn add<'a>(
        &self,
        came: impl IntoIterator<Item = (&'a str, &'a VaultPath)>,
    ) -> Result<(), ImportError> {
        let lines = came.into_iter().map(|(key, path)| Line::Came {
            key: key.to_owned(),
            path: path.clone(),
        });
        self.append(lines)
    }

    /// Takes back what [`add`](Self::add) said.
    pub(crate) fn remove(&self, keys: Vec<String>) -> Result<(), ImportError> {
        match keys.is_empty() {
            true => Ok(()),
            false => self.append(keys.into_iter().map(|key| Line::Failed { key })),
        }
    }

    fn append(&self, lines: impl IntoIterator<Item = Line>) -> Result<(), ImportError> {
        match &self.location {
            Some(location) => {
                append(location, lines).map_err(|error| ImportError::write(location, error))
            }
            None => Ok(()),
        }
    }
}

/// Keeps every record in `folder` right after something moved in their vault.
pub fn record_move(folder: &Path, from: &VaultPath, to: &VaultPath) -> io::Result<()> {
    let records = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        records => records?,
    };
    for record in records {
        let (from, to) = (from.clone(), to.clone());
        append(&record?.path(), [Line::Moved { from, to }])?;
    }
    Ok(())
}

fn append(location: &Path, lines: impl IntoIterator<Item = Line>) -> io::Result<()> {
    // A line that the app did not finish writing ends here.
    let mut text = b"\n".to_vec();
    for line in lines {
        serde_json::to_writer(&mut text, &line)?;
        text.push(b'\n');
    }
    if let Some(folder) = location.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut file = File::options().append(true).create(true).open(location)?;
    file.write_all(&text)
}

fn follow(place: &mut VaultPath, from: &VaultPath, to: &VaultPath) {
    if !place.is_within(from) {
        return;
    }
    let rest = place.as_str()[from.as_str().len()..].trim_start_matches('/');
    let moved = match rest {
        "" => Ok(to.clone()),
        rest => to.resolve(rest),
    };
    if let Ok(moved) = moved {
        *place = moved;
    }
}
