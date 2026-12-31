use std::{io, path::Path};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    Error, Result, Vault,
    inner::Known,
    path::VaultPath,
    state::{config_folder, parse_file},
};

const VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultInfo {
    #[serde(default = "version")]
    version: u32,
    /// Never changes once the vault exists: sync recognizes the vault by it.
    #[serde(deserialize_with = "non_empty")]
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    created_at: Option<String>,
}

fn version() -> u32 {
    VERSION
}

fn non_empty<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let id = String::deserialize(deserializer)?;
    match id.trim() {
        "" => Err(serde::de::Error::custom("the vault id is empty")),
        id => Ok(id.to_owned()),
    }
}

fn info_path() -> VaultPath {
    config_folder().child("vault.json")
}

impl VaultInfo {
    /// Reads it from a folder without opening the vault. Nothing when the folder is not a vault.
    pub fn of_folder(folder: &Path) -> Result<Option<Self>> {
        let path = info_path();
        parse_file(&folder.join(path.as_str()), &path)
    }

    /// Whether a folder is a vault, also when what makes it one is damaged.
    pub fn is_in(folder: &Path) -> bool {
        folder.join(info_path().as_str()).is_file()
    }
}

impl Vault {
    pub fn info(&self) -> Result<VaultInfo> {
        let path = info_path();
        self.read_json(&path)?.ok_or(Error::NotFound(path))
    }

    pub fn set_name(&self, name: Option<&str>) -> Result<()> {
        let name = name.map(str::trim).filter(|name| !name.is_empty());
        self.update_json(&info_path(), None, |info: &mut VaultInfo| {
            info.name = name.map(str::to_owned);
        })
    }

    pub(crate) fn ensure_info(&self) -> Result<()> {
        let path = info_path();
        if self.read_json::<VaultInfo>(&path)?.is_some() {
            return Ok(());
        }
        let info = VaultInfo {
            version: VERSION,
            id: Uuid::new_v4().to_string(),
            name: None,
            created_at: Some(format!("{:.3}", Timestamp::now())),
        };
        let location = self.inner.root.join(path.as_str());
        let bytes = serde_json::to_vec_pretty(&info).map_err(|source| Error::InvalidState {
            path: path.clone(),
            source,
        })?;
        let failed = |error| Error::io(&location, error);
        let staged = self.inner.staging.new_file(&bytes).map_err(failed)?;
        let revision = staged.revision();
        match staged.place(&location) {
            Ok(()) => {
                self.inner.remember(&path, Known::File(revision));
                Ok(())
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
            Err(error) => Err(failed(error)),
        }
    }
}
