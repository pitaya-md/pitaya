use css::ColorScheme;
use font_files::{MOST_BYTES, MOST_BYTES_OF_THEME};
use plugin_host::Permission;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;
use vault::{PathError, VaultPath};

use crate::{Catalog, Entry, EntryId, Kind, Refusal, Repository, Web, WebError};

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const STYLES: &str = "styles.css";
const MAX_MANIFEST: u64 = 1024 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum PackageError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Web(#[from] WebError),
    #[error("the answer of GitHub is not valid: {0}")]
    Release(serde_json::Error),
    #[error("the release has no {0}")]
    Missing(String),
    #[error("{0} is not the file that was released")]
    Changed(String),
    #[error("its manifest is not valid: {0}")]
    Plugin(serde_json::Error),
    #[error("its manifest is not valid: {0}")]
    Theme(#[from] theme::ManifestError),
    #[error("its manifest names a file outside of it: {0}")]
    Path(#[from] PathError),
    #[error("the release is of \"{0}\"")]
    OtherId(String),
    #[error("the marketplace does not have it")]
    NotListed,
}

/// What the last release says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    pub version: String,
    pub min_app_version: Option<String>,
    /// What a plugin asks for.
    pub permissions: Vec<Permission>,
}

/// The files of one release, checked and ready to install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub kind: Kind,
    pub id: EntryId,
    pub details: Details,
    /// Their paths start at the folder of the plugin or theme.
    pub(crate) files: Vec<(VaultPath, Vec<u8>)>,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: Url,
    /// Releases from before GitHub had it are without one.
    digest: Option<String>,
}

pub(crate) struct Manifest {
    pub id: String,
    details: Details,
    /// What it cannot do without, besides itself.
    pub needs: Vec<VaultPath>,
}

impl Manifest {
    fn of(entry: &Entry, source: &[u8]) -> Result<Self, PackageError> {
        let manifest = Self::read(entry.kind, source)?;
        if manifest.id == entry.id.as_str() {
            Ok(manifest)
        } else {
            Err(PackageError::OtherId(manifest.id))
        }
    }

    pub fn read(kind: Kind, source: &[u8]) -> Result<Self, PackageError> {
        Ok(match kind {
            Kind::Plugin => {
                let manifest: plugin_host::Manifest =
                    serde_json::from_slice(source).map_err(PackageError::Plugin)?;
                let details = Details {
                    version: manifest.version.clone(),
                    min_app_version: Some(manifest.min_app_version.clone())
                        .filter(|version| !version.is_empty()),
                    permissions: manifest.permissions.clone(),
                };
                let needs = vec![VaultPath::parse(manifest.main_file())?];
                Self {
                    id: manifest.id.to_string(),
                    details,
                    needs,
                }
            }
            Kind::Theme => {
                let manifest = theme::Manifest::parse(&String::from_utf8_lossy(source))?;
                let details = Details {
                    version: manifest.version.to_string(),
                    min_app_version: manifest.min_app_version.as_deref().map(str::to_owned),
                    permissions: Vec::new(),
                };
                let sheets = &manifest.colorschemes;
                let mut needs = vec![VaultPath::parse(sheets.dark.as_str())?];
                let light = VaultPath::parse(sheets.light.as_str())?;
                if !needs.contains(&light) {
                    needs.push(light);
                }
                Self {
                    id: manifest.id.to_string(),
                    details,
                    needs,
                }
            }
        })
    }
}

impl Release {
    fn fetch_last(web: &dyn Web, repository: &Repository) -> Result<Self, PackageError> {
        let address = format!("https://api.github.com/repos/{repository}/releases/latest");
        let release = match web.get(&address_of(&address), MAX_MANIFEST) {
            Err(WebError::NotFound(_)) => {
                return Err(PackageError::Missing("files yet".to_owned()));
            }
            release => release?,
        };
        serde_json::from_slice(&release).map_err(PackageError::Release)
    }

    fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// Assets have no folders, so a file in one is there under its name alone.
    fn file(&self, path: &VaultPath) -> Result<&Asset, PackageError> {
        let found = self.asset(path.as_str());
        let found = found.or_else(|| self.asset(path.name()));
        found.ok_or_else(|| PackageError::Missing(path.as_str().to_owned()))
    }
}

impl Asset {
    fn download(&self, web: &dyn Web, limit: u64) -> Result<Vec<u8>, PackageError> {
        let bytes = web.get(&self.browser_download_url, limit)?;
        let digest = self.digest.as_deref();
        if let Some(expected) = digest.and_then(|digest| digest.strip_prefix("sha256:")) {
            let actual: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(PackageError::Changed(self.name.clone()));
            }
        }
        Ok(bytes)
    }
}

impl Details {
    /// Reads only the manifest, for a person who has not decided yet.
    pub fn fetch(web: &dyn Web, entry: &Entry) -> Result<Self, PackageError> {
        let repository = entry.repository.as_ref();
        let repository = repository.ok_or(PackageError::NotListed)?;
        let address =
            format!("https://github.com/{repository}/releases/latest/download/{MANIFEST}");
        let source = web.get(&address_of(&address), MAX_MANIFEST)?;
        Ok(Manifest::of(entry, &source)?.details)
    }
}

impl Package {
    /// Downloads the last release into memory. Nothing is refused later, so whatever is wrong with
    /// it leaves the vault as it is.
    pub fn fetch(web: &dyn Web, entry: &Entry, catalog: &Catalog) -> Result<Self, PackageError> {
        catalog.check(entry, None)?;
        let repository = entry.repository.as_ref();
        let repository = repository.ok_or(PackageError::NotListed)?;
        let release = Release::fetch_last(web, repository)?;
        catalog.check(entry, Some(&release.tag_name))?;
        let manifest_path = VaultPath::parse(MANIFEST)?;
        let source = release.file(&manifest_path)?.download(web, MAX_MANIFEST)?;
        let Manifest { details, needs, .. } = Manifest::of(entry, &source)?;
        catalog.check(entry, Some(&details.version))?;

        let mut files = vec![(manifest_path, source)];
        for path in needs {
            let bytes = release.file(&path)?.download(web, MAX_FILE)?;
            files.push((path, bytes));
        }
        if entry.kind == Kind::Theme {
            let named = download_named(web, &release, &files)?;
            files.extend(named);
        }
        if entry.kind == Kind::Plugin
            && let Some(styles) = release.asset(STYLES)
        {
            files.push((VaultPath::parse(STYLES)?, styles.download(web, MAX_FILE)?));
        }
        Ok(Self {
            kind: entry.kind,
            id: entry.id.clone(),
            details,
            files,
        })
    }
}

/// Fonts, icons and pictures.
const MOST_NAMED: usize =
    font_files::MOST_FILES + icon_files::MOST_FILES + picture_files::MOST_FILES;

/// The files that the stylesheets of a theme name. A theme works without them, so one that the release
/// lacks is left out.
fn download_named(
    web: &dyn Web,
    release: &Release,
    files: &[(VaultPath, Vec<u8>)],
) -> Result<Vec<(VaultPath, Vec<u8>)>, PackageError> {
    let paths = named_files(|name| {
        let file = files.iter().find(|(path, _)| path.as_str() == name);
        file.map(|(_, bytes)| bytes.clone())
    })?;
    let (mut named, mut size) = (Vec::new(), 0);
    for path in paths.into_iter().take(MOST_NAMED) {
        let Ok(asset) = release.file(&path) else {
            log::warn!("the release has no {}", path.as_str());
            continue;
        };
        let bytes = asset.download(web, MOST_BYTES as u64)?;
        size += bytes.len();
        if size > MOST_BYTES_OF_THEME {
            log::warn!("the files of the theme are too large");
            break;
        }
        named.push((path, bytes));
    }
    Ok(named)
}

/// The files that the stylesheets of a theme name. `read` gives the files of the theme by their paths.
pub(crate) fn named_files(
    read: impl Fn(&str) -> Option<Vec<u8>>,
) -> Result<Vec<VaultPath>, PackageError> {
    let text = |name: &str| {
        let bytes = read(name).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let manifest = theme::Manifest::parse(&text(MANIFEST))?;
    let mut paths = Vec::new();
    for scheme in [ColorScheme::Light, ColorScheme::Dark] {
        let source = text(manifest.stylesheet(scheme).as_str());
        for file in theme::ThemeFiles::named_by(&manifest, scheme, &source).all() {
            let path = VaultPath::parse(file.as_str())?;
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    Ok(paths)
}

fn address_of(address: &str) -> Url {
    Url::parse(address).unwrap_or_else(|error| unreachable!("{address} is an address: {error}"))
}
