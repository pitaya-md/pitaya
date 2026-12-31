use std::{fs, io, path::Path, sync::Arc};

use css::ColorScheme;
use theme::Manifest;
use vault::{Vault, VaultPath};

const FOLDER: &str = ".pitaya/themes";

/// A community theme in a vault, with its stylesheets.
#[derive(Clone, Debug, PartialEq)]
pub struct InstalledTheme {
    pub manifest: Manifest,
    pub folder: VaultPath,
    light: Arc<str>,
    dark: Arc<str>,
}

impl InstalledTheme {
    pub(crate) fn source(&self, scheme: ColorScheme) -> &str {
        match scheme {
            ColorScheme::Light => &self.light,
            ColorScheme::Dark => &self.dark,
        }
    }

    /// Blocks. The themes that cannot be read are left out.
    pub(crate) fn load_all(vault: &Vault) -> Vec<Self> {
        let folder = vault.location().join(FOLDER);
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::warn!("{}: {error}", folder.display());
                }
                return Vec::new();
            }
        };
        let folders = entries
            .filter_map(Result::ok)
            .filter(|entry| !entry.file_name().as_encoded_bytes().starts_with(b"."))
            .map(|entry| entry.path())
            .filter(|path| path.is_dir());
        let mut themes: Vec<_> = folders
            .filter_map(|folder| {
                let theme = Self::load(&folder);
                theme
                    .inspect_err(|error| log::warn!("{}: {error}", folder.display()))
                    .ok()
            })
            .collect();
        themes.sort_by(|a, b| a.manifest.display_name.cmp(&b.manifest.display_name));
        themes
    }

    pub(crate) fn are_among(paths: &[VaultPath]) -> bool {
        VaultPath::parse(FOLDER).is_ok_and(|folder| {
            paths
                .iter()
                .any(|path| path.is_within(&folder) || folder.is_within(path))
        })
    }

    fn load(folder: &Path) -> io::Result<Self> {
        let invalid = |error| io::Error::new(io::ErrorKind::InvalidData, error);
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        let path = VaultPath::parse(&format!("{FOLDER}/{name}")).map_err(invalid)?;
        let manifest = fs::read_to_string(folder.join("manifest.json"))?;
        let manifest = Manifest::parse(&manifest)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for issue in &manifest.option_issues {
            log::warn!("{path}: {issue}");
        }
        let sheet = |scheme| fs::read_to_string(folder.join(manifest.stylesheet(scheme).as_str()));
        Ok(Self {
            light: sheet(ColorScheme::Light)?.into(),
            dark: sheet(ColorScheme::Dark)?.into(),
            manifest,
            folder: path,
        })
    }
}
