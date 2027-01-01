use std::path::Path;

use serde_json::{Map, Value};
use settings::{DeviceFile, DeviceSettings, VaultFile, VaultSettings};

use crate::{
    CoreError, OpenVault,
    error::{failed, json, read},
};

/// Every function returns all the settings of a file, as JSON. `changes` holds some of them, in the
/// same shape.
#[uniffi::export]
impl OpenVault {
    /// What belongs to the vault and follows it to every device.
    pub fn settings(&self) -> Result<String, CoreError> {
        json(
            &VaultSettings::load(&self.vault)
                .map_err(failed)?
                .to_stored(),
        )
    }

    pub fn change_settings(&self, changes: &str) -> Result<String, CoreError> {
        let changes = VaultSettings::read_changes(&read::<Map<String, Value>>(changes)?);
        let settings = VaultSettings::update(&self.vault, changes.map_err(failed)?);
        json(&settings.map_err(failed)?.to_stored())
    }
}

/// What belongs to this device, whatever vault is open. `folder` is where the app keeps its own
/// files.
#[uniffi::export]
pub fn device_settings(folder: &str) -> Result<String, CoreError> {
    let settings = DeviceFile::in_folder(Path::new(folder)).load();
    json(&settings.map_err(failed)?.to_stored())
}

#[uniffi::export]
pub fn change_device_settings(folder: &str, changes: &str) -> Result<String, CoreError> {
    let changes = DeviceSettings::read_changes(&read::<Map<String, Value>>(changes)?);
    let settings = DeviceFile::in_folder(Path::new(folder)).update(changes.map_err(failed)?);
    json(&settings.map_err(failed)?.to_stored())
}

/// The settings of the vault and of the device as they are before anyone changes them, in one JSON
/// object.
#[uniffi::export]
pub fn default_settings() -> Result<String, CoreError> {
    let mut settings = VaultSettings::default().to_stored();
    for (section, values) in DeviceSettings::default().to_stored() {
        settings.entry(section).or_insert(values);
    }
    json(&settings)
}
