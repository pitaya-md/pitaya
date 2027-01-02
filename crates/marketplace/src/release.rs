use language::tr;
use std::path::Path;

use css::ColorScheme;
use font_files::{MOST_BYTES, MOST_BYTES_OF_THEME};
use sha2::{Digest, Sha256};
use thiserror::Error;
use url::Url;
use vault::{PathError, VaultPath};

use crate::{Blocks, Entry, EntryId, Kind, Listing, Refusal, Web, WebError, entry::ReleaseFile};

pub(crate) const MANIFEST: &str = theme::Manifest::FILE;
const MAX_MANIFEST: u64 = 1024 * 1024;
const MAX_FILE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum PackageError {
    #[error(transparent)]
    Refused(#[from] Refusal),
    #[error(transparent)]
    Web(#[from] WebError),
    #[error("{}", tr!("the release has no {file}", file = .0))]
    Missing(String),
    #[error("{}", tr!("the author took down the files of this version"))]
    Gone,
    #[error("{}", tr!("{file} is not the file that the marketplace checked, so nothing was \
                       installed", file = .0))]
    Changed(String),
    #[error("{}", tr!("its manifest is not valid: {error}", error = .0))]
    Plugin(serde_json::Error),
    #[error("{}", tr!("its manifest is not valid: {error}", error = .0))]
    Theme(#[from] theme::ManifestError),
    #[error("{}", tr!("its manifest names a file outside of it: {error}", error = .0))]
    Path(#[from] PathError),
    #[error("{}", tr!("the release is of \"{id}\"", id = .0))]
    OtherId(String),
}

/// The files of one release, checked and ready to install.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub kind: Kind,
    pub id: EntryId,
    /// Their paths start at the folder of the plugin or theme.
    pub(crate) files: Vec<(VaultPath, Vec<u8>)>,
}

pub(crate) struct Manifest {
    pub id: String,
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
                let manifest: plugin_manifest::Manifest =
                    serde_json::from_slice(source).map_err(PackageError::Plugin)?;
                let mut needs = vec![VaultPath::parse(manifest.main_file())?];
                if let Some(styles) = &manifest.styles {
                    needs.push(VaultPath::parse(styles)?);
                }
                Self {
                    id: manifest.id.to_string(),
                    needs,
                }
            }
            Kind::Theme => {
                let manifest = theme::Manifest::parse(&String::from_utf8_lossy(source))?;
                let sheets = &manifest.colorschemes;
                let mut needs = vec![VaultPath::parse(sheets.dark.as_str())?];
                let light = VaultPath::parse(sheets.light.as_str())?;
                if !needs.contains(&light) {
                    needs.push(light);
                }
                Self {
                    id: manifest.id.to_string(),
                    needs,
                }
            }
        })
    }
}

impl Listing {
    /// A release has no folders, so a file in one is there under its name alone.
    fn file(&self, path: &VaultPath) -> Result<&ReleaseFile, PackageError> {
        let mut files = self.files.iter();
        let found = files.find(|file| file.name == path.name());
        found.ok_or_else(|| PackageError::Missing(path.as_str().to_owned()))
    }

    /// Takes a file only as it was when the marketplace checked it.
    fn download(
        &self,
        web: &dyn Web,
        file: &ReleaseFile,
        limit: u64,
    ) -> Result<Vec<u8>, PackageError> {
        let changed = || PackageError::Changed(file.name.clone());
        let (repository, tag, name) = (&self.repository, &self.tag, &file.name);
        let address = format!("https://github.com/{repository}/releases/download/{tag}/{name}");
        let address = Url::parse(&address).map_err(|_| PackageError::Missing(name.clone()))?;
        let bytes = web
            .get(&address, file.size.min(limit))
            .map_err(|error| match error {
                WebError::NotFound(_) => PackageError::Gone,
                WebError::TooLarge(_) => changed(),
                error => error.into(),
            })?;
        let digest: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if digest == file.sha256 {
            Ok(bytes)
        } else {
            Err(changed())
        }
    }
}

impl Package {
    /// Downloads the version in the list into memory, after another look at what is blocked. Nothing
    /// is refused later, so whatever is wrong with it leaves the vault as it is.
    pub fn fetch(web: &dyn Web, entry: &Entry, lists: &Path) -> Result<Self, PackageError> {
        let blocks = Blocks::fetch(web, lists).map_err(|error| {
            log::warn!("the blocks of the marketplace: {error}");
            Refusal::NoBlockList
        })?;
        let listing = entry.available()?;
        blocks.check(entry, &listing.version)?;
        let manifest_path = VaultPath::parse(MANIFEST)?;
        let source = listing.download(web, listing.file(&manifest_path)?, MAX_MANIFEST)?;
        let Manifest { needs, .. } = Manifest::of(entry, &source)?;

        let mut files = vec![(manifest_path, source)];
        for path in needs {
            let bytes = listing.download(web, listing.file(&path)?, MAX_FILE)?;
            files.push((path, bytes));
        }
        if entry.kind == Kind::Theme {
            let named = download_named(web, listing, &files)?;
            files.extend(named);
        }
        Ok(Self {
            kind: entry.kind,
            id: entry.id.clone(),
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
    listing: &Listing,
    files: &[(VaultPath, Vec<u8>)],
) -> Result<Vec<(VaultPath, Vec<u8>)>, PackageError> {
    let paths = named_files(|name| {
        let file = files.iter().find(|(path, _)| path.as_str() == name);
        file.map(|(_, bytes)| bytes.clone())
    })?;
    let (mut named, mut size) = (Vec::new(), 0);
    for path in paths.into_iter().take(MOST_NAMED) {
        let Ok(file) = listing.file(&path) else {
            log::warn!("the release has no {}", path.as_str());
            continue;
        };
        let bytes = listing.download(web, file, MOST_BYTES as u64)?;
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
