use thiserror::Error;
use vault::{Error, PathError, Vault, VaultPath};

use crate::{
    EntryId, Kind, Package,
    release::{MANIFEST, Manifest, STYLES, named_files},
};

const NEW: &str = ".install-";
const OLD: &str = ".previous-";

#[derive(Debug, Error)]
pub enum InstallError {
    #[error(transparent)]
    Vault(#[from] Error),
    #[error(transparent)]
    Path(#[from] PathError),
    #[error("{0} already holds something else. Move or delete that folder, and try again.")]
    Occupied(String),
    #[error("{0} is a link or has a name that Pitaya cannot keep. Move it, and try again.")]
    CannotKeep(String),
}

impl Package {
    /// Puts the files into `folder`, which may hold an earlier version but nothing else. What is in
    /// it besides the code of that version stays. A plugin must not run meanwhile. After an error
    /// the earlier version is there as before.
    pub fn install(&self, vault: &Vault, folder: &VaultPath) -> Result<(), InstallError> {
        let new = beside(folder, NEW)?;
        let old = beside(folder, OLD)?;
        if !is_there(vault, folder)? && is_there(vault, &old)? {
            vault.rename(&old, folder)?;
        }
        remove(vault, &new)?;
        let staged = self.stage(vault, folder, &new);
        let installed = staged.and_then(|()| swap(vault, folder, &new, &old));
        if installed.is_err()
            && let Err(error) = remove(vault, &new)
        {
            log::warn!("could not remove {}: {error}", new.as_str());
        }
        installed
    }

    fn stage(
        &self,
        vault: &Vault,
        folder: &VaultPath,
        new: &VaultPath,
    ) -> Result<(), InstallError> {
        for (path, bytes) in &self.files {
            vault.create(&new.resolve(path.as_str())?, bytes)?;
        }
        if !is_there(vault, folder)? {
            return Ok(());
        }
        let code = self.code_in(vault, folder)?;
        if let Some(name) = vault.uncommon_config_files(folder)?.first() {
            return Err(InstallError::CannotKeep(name.display().to_string()));
        }
        for (path, _) in vault.config_files(folder)? {
            let below = path.as_str()[folder.as_str().len()..].trim_start_matches('/');
            let is_new = self.files.iter().any(|(file, _)| file.as_str() == below);
            if is_new || code.iter().any(|code| code.as_str() == below) {
                continue;
            }
            let kept = vault.read_bytes(&path)?;
            vault.create(&new.resolve(below)?, kept.bytes)?;
        }
        Ok(())
    }

    /// The files that belong to the version in `folder`.
    fn code_in(&self, vault: &Vault, folder: &VaultPath) -> Result<Vec<VaultPath>, InstallError> {
        let occupied = || InstallError::Occupied(folder.as_str().to_owned());
        let manifest = match vault.read_bytes(&folder.resolve(MANIFEST)?) {
            Err(Error::NotFound(_)) => return Err(occupied()),
            manifest => manifest?,
        };
        let manifest = Manifest::read(self.kind, &manifest.bytes).map_err(|_| occupied())?;
        if manifest.id != self.id.as_str() {
            return Err(occupied());
        }
        let mut code = manifest.needs;
        code.push(VaultPath::parse(MANIFEST)?);
        match self.kind {
            Kind::Plugin => code.push(VaultPath::parse(STYLES)?),
            Kind::Theme => {
                let files = named_files(|name| {
                    let file = folder.resolve(name).ok()?;
                    Some(vault.read_bytes(&file).ok()?.bytes)
                });
                code.extend(files.map_err(|_| occupied())?);
            }
        }
        Ok(code)
    }
}

fn swap(
    vault: &Vault,
    folder: &VaultPath,
    new: &VaultPath,
    old: &VaultPath,
) -> Result<(), InstallError> {
    let is_update = is_there(vault, folder)?;
    if is_update {
        remove(vault, old)?;
        vault.rename(folder, old)?;
    }
    if let Err(error) = vault.rename(new, folder) {
        if is_update && let Err(error) = vault.rename(old, folder) {
            log::error!("{} is left in {}: {error}", folder.as_str(), old.as_str());
        }
        return Err(error.into());
    }
    if is_update && let Err(error) = remove(vault, old) {
        log::warn!("could not remove {}: {error}", old.as_str());
    }
    Ok(())
}

/// Deletes a plugin or theme with everything in its folder. It cannot come back.
pub fn uninstall(vault: &Vault, folder: &VaultPath) -> Result<(), InstallError> {
    remove(vault, folder)
}

/// Ends what a crash interrupted. An earlier version whose place is empty goes back there. Must not
/// run during an installation. Returns whether there was something to do.
pub fn clean_up(vault: &Vault) -> Result<bool, InstallError> {
    let mut is_changed = false;
    for kind in Kind::ALL {
        let parent = kind.folder();
        let entries = match vault.list(&parent) {
            Err(Error::NotFound(_)) => continue,
            entries => entries?,
        };
        for entry in entries.iter().filter(|entry| entry.is_folder()) {
            if let Some(name) = entry.name().strip_prefix(OLD) {
                is_changed = true;
                let folder = parent.resolve(name)?;
                if is_there(vault, &folder)? {
                    remove(vault, entry.path())?;
                } else {
                    vault.rename(entry.path(), &folder)?;
                }
            } else if entry.name().starts_with(NEW) {
                is_changed = true;
                remove(vault, entry.path())?;
            }
        }
    }
    Ok(is_changed)
}

impl EntryId {
    /// Where the marketplace installs it.
    pub fn folder(&self, kind: Kind) -> Result<VaultPath, PathError> {
        kind.folder().resolve(self.as_str())
    }
}

fn beside(folder: &VaultPath, prefix: &str) -> Result<VaultPath, PathError> {
    let parent = folder.parent().unwrap_or_else(VaultPath::root);
    parent.resolve(&format!("{prefix}{}", folder.name()))
}

fn is_there(vault: &Vault, folder: &VaultPath) -> Result<bool, Error> {
    match vault.stat(folder) {
        Ok(_) => Ok(true),
        Err(Error::NotFound(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

fn remove(vault: &Vault, folder: &VaultPath) -> Result<(), InstallError> {
    match vault.delete(folder) {
        Ok(id) => Ok(vault.delete_trashed(&id)?),
        Err(Error::NotFound(_)) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
