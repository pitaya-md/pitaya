use language::tr;
use serde_json::{Map, Value};
use vault::{StatePath, StatePathError, Vault, VaultPath};

use crate::{Comments, threads::VERSION};

const FOLDER: &str = "comments";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Vault(#[from] vault::Error),
    #[error(transparent)]
    Path(#[from] StatePathError),
    /// Nothing was written.
    #[error("{}", tr!("a newer version of Pitaya wrote the comments of {note}", note = .0))]
    Newer(VaultPath),
}

/// The file with the comments of a note.
pub fn sidecar(note: &VaultPath) -> Result<StatePath, StatePathError> {
    StatePath::parse(&format!("{FOLDER}/{note}.json"))
}

/// Whether a change at `path` in `.pitaya/` can be one of the comments of `note`.
pub fn holds(path: &VaultPath, note: &VaultPath) -> bool {
    sidecar(note).is_ok_and(|sidecar| sidecar.as_vault_path().is_within(path))
}

/// The notes whose comments are at `path` or below it, for a path in `.pitaya/`. Blocks.
pub fn commented_notes(vault: &Vault, path: &VaultPath) -> Result<Vec<VaultPath>, Error> {
    let folder = below(&VaultPath::root())?;
    let note_of = |sidecar: &VaultPath| {
        let note = sidecar.as_str().strip_prefix(folder.as_str())?;
        VaultPath::parse(note.strip_prefix('/')?.strip_suffix(".json")?).ok()
    };
    let below = if folder.is_within(path) {
        &folder
    } else if path.is_within(&folder) {
        match note_of(path) {
            Some(note) => return Ok(vec![note]),
            None => path,
        }
    } else {
        return Ok(Vec::new());
    };
    let files = vault.config_files(below)?;
    Ok(files.iter().filter_map(|(file, _)| note_of(file)).collect())
}

/// Blocks. The comments of a note without any are empty.
pub fn read(vault: &Vault, note: &VaultPath) -> Result<Comments, Error> {
    let comments: Comments = vault.read_state(&sidecar(note)?)?.unwrap_or_default();
    if comments.version > VERSION {
        return Err(Error::Newer(note.clone()));
    }
    Ok(comments)
}

/// Changes the comments of a note and returns them as they are then. Blocks. `change` runs again when
/// another program changed the file meanwhile.
///
/// The file stays when the last thread goes away. It merges with what other devices do at that time,
/// and a deleted file does not.
pub fn change<R>(
    vault: &Vault,
    note: &VaultPath,
    mut change: impl FnMut(&mut Comments) -> R,
) -> Result<(R, Comments), Error> {
    let changed = vault.update_state(&sidecar(note)?, |comments: &mut Comments| {
        (comments.version <= VERSION).then(|| (change(comments), comments.clone()))
    })?;
    changed.ok_or_else(|| Error::Newer(note.clone()))
}

/// Takes the comments along when a note, or a folder with notes, was renamed. Blocks. They join the
/// ones that are at the new place already.
pub fn relocate(vault: &Vault, from: &VaultPath, to: &VaultPath) -> Result<(), Error> {
    let (old, new) = (sidecar(from)?, sidecar(to)?);
    move_file(vault, &old, &new)?;

    let (folder, target) = (below(from)?, below(to)?);
    match vault.rename(&folder, &target) {
        Ok(_) | Err(vault::Error::NotFound(_)) => return Ok(()),
        Err(vault::Error::AlreadyExists(_)) => {}
        Err(error) => return Err(error.into()),
    }
    for (path, _) in vault.config_files(&folder)? {
        let Some(rest) = path.as_str().strip_prefix(folder.as_str()) else {
            continue;
        };
        let moved = format!("{target}{rest}");
        let (Some(old), Some(new)) = (state_path(path.as_str()), state_path(&moved)) else {
            continue;
        };
        move_file(vault, &old, &new)?;
    }
    Ok(())
}

/// The folder with the comments of what is in the folder `path`.
fn below(path: &VaultPath) -> Result<VaultPath, StatePathError> {
    Ok(VaultPath::parse(&format!(".pitaya/{FOLDER}/{path}"))?)
}

fn state_path(path: &str) -> Option<StatePath> {
    StatePath::parse(path.strip_prefix(".pitaya/")?).ok()
}

fn move_file(vault: &Vault, from: &StatePath, to: &StatePath) -> Result<(), Error> {
    match vault.rename(from.as_vault_path(), to.as_vault_path()) {
        Ok(_) | Err(vault::Error::NotFound(_)) => return Ok(()),
        Err(vault::Error::AlreadyExists(_)) => {}
        Err(error) => return Err(error.into()),
    }
    let Some(moved) = vault.read_state::<Value>(from)? else {
        return Ok(());
    };
    vault.update_state(to, |there: &mut Value| join(there, &moved))?;
    vault.remove_state(from)?;
    // Changes nothing, unless both paths were one file for the disk and it is gone now.
    vault.update_state(to, |there: &mut Value| join(there, &moved))?;
    Ok(())
}

/// Adds what `moved` says to `there`, with what this version does not know. Of a thread or message
/// that both have, the later state counts.
fn join(there: &mut Value, moved: &Value) {
    let Some(moved) = moved.as_object() else {
        return;
    };
    let Some(there) = there.as_object_mut() else {
        *there = Value::Object(moved.clone());
        return;
    };
    let version = |file: &Map<String, Value>| file.get("version").and_then(Value::as_u64);
    if version(moved) > version(there) {
        copy(there, moved, &["version"]);
    }
    join_entries(there, moved, "threads", |thread, moved| {
        if time(moved, "resolvedAt") > time(thread, "resolvedAt") {
            copy(thread, moved, &["resolvedAt", "resolvedBy"]);
        }
        join_entries(thread, moved, "messages", |message, moved| {
            if last_change(moved) > last_change(message) {
                let older = std::mem::replace(message, moved.clone());
                add_missing(message, &older);
            }
            add_missing(message, moved);
        });
        add_missing(thread, moved);
    });
    add_missing(there, moved);
}

/// Joins the objects that `there` and `moved` have in `field`, by their ids.
fn join_entries(
    there: &mut Map<String, Value>,
    moved: &Map<String, Value>,
    field: &str,
    join: impl Fn(&mut Map<String, Value>, &Map<String, Value>),
) {
    let (Some(there), Some(moved)) = (
        there.get_mut(field).and_then(Value::as_object_mut),
        moved.get(field).and_then(Value::as_object),
    ) else {
        return;
    };
    for (id, entry) in moved {
        match (there.get_mut(id), entry) {
            (Some(Value::Object(there)), Value::Object(entry)) => join(there, entry),
            (Some(_), _) => {}
            (None, _) => {
                there.insert(id.clone(), entry.clone());
            }
        }
    }
}

fn add_missing(there: &mut Map<String, Value>, moved: &Map<String, Value>) {
    for (field, value) in moved {
        there.entry(field).or_insert_with(|| value.clone());
    }
}

fn copy(there: &mut Map<String, Value>, moved: &Map<String, Value>, fields: &[&str]) {
    for field in fields {
        if let Some(value) = moved.get(*field) {
            there.insert((*field).to_owned(), value.clone());
        }
    }
}

fn time(entry: &Map<String, Value>, field: &str) -> Option<i64> {
    entry.get(field).and_then(Value::as_i64)
}

fn last_change(message: &Map<String, Value>) -> Option<i64> {
    let times = ["createdAt", "editedAt", "deletedAt"];
    times.iter().filter_map(|field| time(message, field)).max()
}
