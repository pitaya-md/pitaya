//! What the person of this phone may change in a vault, for the time without the server. The app
//! keeps it as the desktop does, in a `state.json` among its own files.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use parking_lot::Mutex;
use serde_json::{Map, Value, json};
use sync::{Access, SyncPreferences, VaultId};
use sync_engine::{Permission, access_from, limits_of};
use vault::Vault;

use crate::open_vault::milliseconds;

/// Every vault is in the same file.
static WRITING: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub(crate) struct KnownAccess {
    /// Where the app keeps it. Nothing is kept until the app says so.
    state: Option<PathBuf>,
    known: Option<(VaultId, Access)>,
    applied: Option<Permission>,
}

impl KnownAccess {
    pub(crate) fn keep_in(&mut self, state: &str) {
        self.state = Some(PathBuf::from(state));
    }

    pub(crate) fn access(&self) -> Option<&Access> {
        self.known.as_ref().map(|(_, access)| access)
    }

    /// Goes back to what was heard last about a vault, unless that is known.
    pub(crate) fn recall(&mut self, vault: &Vault, id: &VaultId) {
        if self.known.as_ref().is_some_and(|(known, _)| known == id) {
            return;
        }
        let kept = self
            .state
            .as_ref()
            .and_then(|state| read_access(state, vault, id));
        self.known = kept.map(|access| (id.clone(), access));
    }

    pub(crate) fn hear(&mut self, vault: &Vault, id: &VaultId, access: &Access) {
        let heard = (id.clone(), access.clone());
        if self.known.as_ref() == Some(&heard) {
            return;
        }
        self.write(vault, Some((id, access)));
        self.known = Some(heard);
    }

    /// The vault left the server, so this person may change everything.
    pub(crate) fn forget(&mut self, vault: &Vault) {
        self.write(vault, None);
        self.known = None;
        self.applied = None;
        Permission::apply(None, vault);
    }

    /// Has the vault refuse what the server would not take.
    pub(crate) fn apply(&mut self, vault: &Vault, preferences: &SyncPreferences) {
        let permission = self.access().map(|access| Permission {
            access: access.clone(),
            preferences: preferences.clone(),
        });
        if permission != self.applied {
            Permission::apply(permission.clone(), vault);
            self.applied = permission;
        }
    }

    fn write(&self, vault: &Vault, heard: Option<(&VaultId, &Access)>) {
        if let Some(state) = &self.state
            && let Err(error) = write_access(state, vault, heard)
        {
            log::error!("the access to a vault cannot be kept: {error}");
        }
    }
}

fn read_access(state: &Path, vault: &Vault, id: &VaultId) -> Option<Access> {
    let state = read_state(state)
        .inspect_err(|error| log::error!("the kept access cannot be read: {error}"))
        .ok()?;
    let vaults = state.get("vaults")?.as_array()?;
    let kept = &vaults[position(vaults, vault)?];
    match kept.get("access") {
        Some(limits) if !limits.is_null() => access_from(limits.clone(), id),
        _ => None,
    }
}

fn write_access(file: &Path, vault: &Vault, heard: Option<(&VaultId, &Access)>) -> io::Result<()> {
    let _turn = WRITING.lock();
    let mut state = read_state(file)?;
    let vaults = state.entry("vaults").or_insert_with(|| json!([]));
    if !vaults.is_array() {
        *vaults = json!([]);
    }
    let Some(vaults) = vaults.as_array_mut() else {
        return Ok(());
    };
    let found = position(vaults, vault);
    if found.is_none() && heard.is_none() {
        return Ok(());
    }
    let mut kept = match found.map(|at| vaults.remove(at)) {
        Some(Value::Object(kept)) => kept,
        _ => Map::new(),
    };
    kept.insert("path".to_owned(), json!(vault.location()));
    if let Ok(info) = vault.info() {
        kept.insert("id".to_owned(), json!(info.id));
    }
    kept.insert("opened".to_owned(), json!(now()));
    kept.remove("access");
    kept.remove("hasFullAccess");
    if let Some((id, access)) = heard {
        match limits_of(access, id) {
            Some(limits) => kept.insert("access".to_owned(), limits),
            None => kept.insert("hasFullAccess".to_owned(), json!(true)),
        };
    }
    vaults.insert(0, Value::Object(kept));
    write_state(file, &state)
}

/// An update of the app on iOS moves the folder of every vault.
fn position(vaults: &[Value], vault: &Vault) -> Option<usize> {
    let path = |kept: &Value| kept["path"].as_str().map(PathBuf::from);
    let is_here = |kept: &Value| path(kept).as_deref() == Some(vault.location());
    vaults.iter().position(is_here).or_else(|| {
        let id = vault.info().ok()?.id;
        let has_moved = |kept: &Value| {
            kept["id"] == id.as_str() && path(kept).is_some_and(|path| !path.exists())
        };
        vaults.iter().position(has_moved)
    })
}

/// A missing or damaged file starts with nothing, as on the desktop.
fn read_state(file: &Path) -> io::Result<Map<String, Value>> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
        Err(error) => return Err(error),
    };
    Ok(serde_json::from_slice(&bytes).unwrap_or_else(|error| {
        log::error!("{} is damaged: {error}", file.display());
        Map::new()
    }))
}

fn write_state(file: &Path, state: &Map<String, Value>) -> io::Result<()> {
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let staged = file.with_extension("json.new");
    fs::write(&staged, serde_json::to_vec_pretty(state)?)?;
    fs::File::open(&staged)?.sync_all()?;
    fs::rename(&staged, file)
}

fn now() -> u64 {
    milliseconds(SystemTime::now()) as u64
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::OpenVault;

    fn link(folder: &Path, remote: &str) {
        let config = json!({ "config": { "remoteVaultId": remote, "enabled": true } });
        fs::write(folder.join(".pitaya/sync.json"), config.to_string()).unwrap();
    }

    fn may_write(folder: &Path, state: &Path) -> [bool; 2] {
        let open = OpenVault::new(folder.to_str().unwrap()).unwrap();
        open.follow_known_access(state.to_str().unwrap());
        ["Plans/a.md", "b.md"].map(|note| open.write_text(note, "text", true).is_ok())
    }

    #[test]
    fn what_the_desktop_keeps_holds_until_the_vault_has_another_link() {
        let files = tempfile::tempdir().unwrap();
        let root = files.path().canonicalize().unwrap();
        let (folder, state) = (root.join("Notes"), root.join("state.json"));
        fs::create_dir(&folder).unwrap();
        let open = OpenVault::new(folder.to_str().unwrap()).unwrap();
        let id = open.identity().unwrap().id;
        drop(open);
        link(&folder, "v1");
        let rules = json!([{ "path": "Plans/", "level": "edit" }]);
        let limits = json!({ "vault": "v1", "base": "view", "rules": rules });
        let kept = json!({ "path": folder, "id": id, "opened": 1, "access": limits });
        let other = json!({ "path": "/other", "opened": 2, "graph": { "depth": 3 } });
        let kept = json!({ "device": "Phone", "vaults": [other, kept] });
        fs::write(&state, kept.to_string()).unwrap();
        assert_eq!(may_write(&folder, &state), [true, false]);

        let moved = root.join("Moved");
        fs::rename(&folder, &moved).unwrap();
        assert_eq!(may_write(&moved, &state), [true, false]);

        link(&moved, "v2");
        assert_eq!(may_write(&moved, &state), [true, true]);

        link(&moved, "v1");
        let open = OpenVault::new(moved.to_str().unwrap()).unwrap();
        open.follow_known_access(state.to_str().unwrap());
        open.stop_sync(true).unwrap();
        assert!(open.write_text("b.md", "text", true).is_ok());
        let left: Value = serde_json::from_slice(&fs::read(&state).unwrap()).unwrap();
        assert_eq!(left["device"], "Phone");
        assert_eq!(left["vaults"][1], other);
        assert_eq!(left["vaults"][0]["path"], json!(moved));
    }
}
