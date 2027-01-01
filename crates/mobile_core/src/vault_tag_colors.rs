use std::collections::HashMap;

use tags::{COLORS, change_colors, read_colors};

use crate::{CoreError, OpenVault, error::failed};

/// A color that the menus of both apps offer for a tag.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct TagColor {
    pub name: String,
    pub color: String,
}

#[uniffi::export]
pub fn tag_palette() -> Vec<TagColor> {
    let colors = COLORS.iter().map(|(name, color)| TagColor {
        name: (*name).to_owned(),
        color: (*color).to_owned(),
    });
    colors.collect()
}

#[uniffi::export]
impl OpenVault {
    /// The color of each tag, in lower case.
    pub fn tag_colors(&self) -> Result<HashMap<String, String>, CoreError> {
        let colors = read_colors(&self.vault).map_err(failed)?;
        Ok(colors.into_iter().collect())
    }

    /// Takes the color of some tags away and then gives others theirs, for everyone in the vault.
    /// Returns all colors.
    pub fn change_tag_colors(
        &self,
        cleared: Vec<String>,
        chosen: HashMap<String, String>,
    ) -> Result<HashMap<String, String>, CoreError> {
        let changed = change_colors(&self.vault, |colors| {
            for tag in &cleared {
                colors.remove(&tag.to_lowercase());
            }
            for (tag, color) in &chosen {
                colors.insert(tag.to_lowercase(), color.clone());
            }
        });
        Ok(changed.map_err(failed)?.into_iter().collect())
    }
}
