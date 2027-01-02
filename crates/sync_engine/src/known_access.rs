//! What this person may change in a linked vault, as the app last heard from the server. A process
//! without the app reads the same file and applies the same limit.

use language::tr;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sync::{Access, AccessLevel, AccessRule, SyncPath, SyncPreferences, SyncRules, VaultId};
use vault::{Vault, VaultPath};

use crate::link::{self, LinkError};

/// The role of this person in one vault, with the preferences that decide what stays out of sync.
#[derive(Clone, Debug, PartialEq)]
pub struct Permission {
    pub access: Access,
    pub preferences: SyncPreferences,
}

impl Permission {
    /// Has the vault refuse what the server would not take. What stays out of sync is free.
    pub fn apply(this: Option<Self>, vault: &Vault) {
        let limited = this.filter(|this| this.access != Access::Full);
        vault.set_permission(limited.map(
            |Self {
                 access,
                 preferences,
             }| {
                let rules = SyncRules::new(preferences);
                move |path: &VaultPath| {
                    rules.ignores_file(path.as_str()) || can_write(&access, path.as_str())
                }
            },
        ));
    }
}

pub fn can_write(access: &Access, path: &str) -> bool {
    path.parse::<SyncPath>()
        .is_ok_and(|path| access.can_write(&path))
}

/// The limits of this person in the vault, for the time without the server. The app keeps them, and
/// not the vault, because the folder can be on another computer with another account too.
#[derive(Serialize, Deserialize)]
struct KnownLimits {
    vault: VaultId,
    base: AccessLevel,
    rules: Vec<AccessRule>,
}

#[derive(Debug, thiserror::Error)]
pub enum UnknownAccess {
    #[error(
        "{}", tr!("what you may change in this vault is not known. Open it in Pitaya and let \
                   sync connect once"))]
    NeverHeard,
    #[error(transparent)]
    Link(#[from] LinkError),
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AppState {
    vaults: Vec<RecentVault>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecentVault {
    path: PathBuf,
    access: Option<serde_json::Value>,
    #[serde(default)]
    has_full_access: bool,
}

/// Has a vault that was opened without the app refuse what this person may not change, as far as the
/// app knew when it wrote `state`. Nothing would tell the person later, as in the app, so a linked
/// vault that the server said nothing about is an error.
pub fn follow_known_access(vault: &Vault, state: &Path) -> Result<(), UnknownAccess> {
    let link = link::read(vault)?;
    let Some(id) = link.vault else {
        return Ok(());
    };
    let known = vault_at(state, vault.location());
    let limited = known
        .as_ref()
        .and_then(|known| access_from(known.access.clone()?, &id));
    let access = match limited {
        Some(access) => access,
        None if known.as_ref().is_some_and(|known| known.has_full_access) => Access::Full,
        None => return Err(UnknownAccess::NeverHeard),
    };
    Permission::apply(
        Some(Permission {
            access,
            preferences: link.preferences,
        }),
        vault,
    );
    Ok(())
}

/// The form of an access for the app to keep. Full access has no limits to keep.
pub fn limits_of(access: &Access, vault: &VaultId) -> Option<serde_json::Value> {
    let Access::Limited { base, rules } = access else {
        return None;
    };
    let limits = KnownLimits {
        vault: vault.clone(),
        base: *base,
        rules: rules.clone(),
    };
    serde_json::to_value(limits)
        .inspect_err(|error| log::error!("the access to a vault cannot be kept: {error}"))
        .ok()
}

/// What this person could change when the app last heard from the server.
pub fn access_from(limits: serde_json::Value, vault: &VaultId) -> Option<Access> {
    let limits = serde_json::from_value::<KnownLimits>(limits);
    let limits = limits
        .inspect_err(|error| log::error!("the last access to a vault cannot be read: {error}"))
        .ok()?;
    (limits.vault == *vault).then_some(Access::Limited {
        base: limits.base,
        rules: limits.rules,
    })
}

fn vault_at(state: &Path, path: &Path) -> Option<RecentVault> {
    let state = read_state(state);
    state.vaults.into_iter().find(|vault| vault.path == path)
}

/// A missing or damaged file starts with nothing, as the app does.
fn read_state(file: &Path) -> AppState {
    match fs::read(file) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            log::error!("{} is damaged: {error}", file.display());
            AppState::default()
        }),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::error!("could not read {}: {error}", file.display());
            }
            AppState::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::{Value, json};

    use super::*;

    /// Whether a vault opened through a path of another form lets `Memory/a.md` and `b.md` change.
    fn allowed(known: Value) -> Result<[bool; 2], UnknownAccess> {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        drop(Vault::open(&root).unwrap());
        let config = json!({ "config": { "remoteVaultId": "v1", "enabled": true } });
        fs::write(root.join(".pitaya/sync.json"), config.to_string()).unwrap();
        let mut recent = json!({ "path": root, "opened": 1 });
        for (key, value) in known.as_object().unwrap() {
            recent[key] = value.clone();
        }
        let state = root.join("state.json");
        fs::write(&state, json!({ "vaults": [recent] }).to_string()).unwrap();
        let (vault, _) = Vault::open_guest(root.join(".pitaya/../")).unwrap();
        follow_known_access(&vault, &state)?;
        Ok(["Memory/a.md", "b.md"].map(|path| vault.may_write(&VaultPath::parse(path).unwrap())))
    }

    #[test]
    fn a_process_without_the_app_writes_only_what_the_role_is_known_to_allow() {
        let limits = |vault: &str| {
            let rules = json!([{ "path": "Memory/", "level": "view" }]);
            json!({ "access": { "vault": vault, "base": "edit", "rules": rules } })
        };
        assert_eq!(allowed(limits("v1")).unwrap(), [false, true]);
        assert_eq!(
            allowed(json!({ "hasFullAccess": true })).unwrap(),
            [true, true]
        );
        assert!(matches!(allowed(json!({})), Err(UnknownAccess::NeverHeard)));
        assert!(matches!(
            allowed(limits("other")),
            Err(UnknownAccess::NeverHeard)
        ));
    }
}
