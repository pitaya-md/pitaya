use std::{collections::BTreeMap, env::consts, io::Read};

use base64ct::{Base64, Encoding};
use jiff::Timestamp;
use language::tr;
use rustls::{SignatureScheme, crypto::aws_lc_rs};
use serde::Deserialize;
use settings::UpdateChannel;
use thiserror::Error;
use url::Url;

use crate::{UpdateError, Version, Web, WebError};

const MANIFEST: &str = "pitaya-update.json";
const SIGNATURE: &str = "pitaya-update.json.sig";
/// What comes before the 32 bytes of an Ed25519 key in the usual form of public keys (SPKI).
const KEY_START: [u8; 12] = [
    0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00,
];
const MOST_BYTES: u64 = 8 * 1024 * 1024;

/// Where the versions of this app come from, and the key that signs them.
#[derive(Clone, Debug)]
pub struct Source {
    /// On GitHub, as `owner/name`.
    repository: String,
    key: [u8; 32],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum SourceError {
    #[error("the repository of the updates is not written as owner/name")]
    Repository,
    #[error("the key of the updates is not an Ed25519 public key")]
    Key,
}

/// A version that its maker signed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub released: Timestamp,
    /// Markdown.
    pub notes: String,
    /// Where a person can read about it and download it.
    pub page: Url,
    /// What this computer needs. A version can come without it.
    pub(crate) package: Option<Package>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Package {
    pub address: Url,
    /// In small hexadecimal digits.
    pub sha256: String,
    pub size: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    version: String,
    channel: String,
    released_at: Timestamp,
    #[serde(default)]
    notes: String,
    platforms: BTreeMap<String, PackageEntry>,
}

#[derive(Deserialize)]
struct PackageEntry {
    r#type: String,
    url: Url,
    sha256: String,
    size: u64,
}

#[derive(Deserialize)]
struct Release {
    draft: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: Url,
}

impl Release {
    fn address(&self, name: &str) -> Option<Url> {
        let asset = self.assets.iter().find(|asset| asset.name == name)?;
        Some(asset.browser_download_url.clone())
    }
}

impl Source {
    /// `key` is a public key in Base64 of its DER form (SPKI).
    pub fn new(repository: &str, key: &str) -> Result<Self, SourceError> {
        let is_name = |name: &str| {
            let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
            name.bytes().all(is_plain) && !name.trim_matches('.').is_empty()
        };
        let (owner, name) = repository.split_once('/').ok_or(SourceError::Repository)?;
        if !is_name(owner) || !is_name(name) {
            return Err(SourceError::Repository);
        }
        let key = Base64::decode_vec(key.trim()).map_err(|_| SourceError::Key)?;
        let key = key.strip_prefix(&KEY_START).ok_or(SourceError::Key)?;
        Ok(Self {
            repository: repository.to_owned(),
            key: key.try_into().map_err(|_| SourceError::Key)?,
        })
    }

    fn address(&self, rest: &str) -> Result<Url, UpdateError> {
        let address = format!("https://github.com/{}/releases/{rest}", self.repository);
        Url::parse(&address).map_err(|error| UpdateError::Manifest(error.to_string()))
    }

    /// Whether a file belongs to a release of the repository.
    fn has(&self, address: &Url) -> bool {
        let start = format!("https://github.com/{}/releases/download/", self.repository);
        address.as_str().starts_with(&start)
    }

    pub(crate) fn latest(
        &self,
        channel: UpdateChannel,
        web: &dyn Web,
    ) -> Result<Update, UpdateError> {
        let (manifest, signature) = match channel {
            UpdateChannel::Stable => (
                self.address(&format!("latest/download/{MANIFEST}"))?,
                self.address(&format!("latest/download/{SIGNATURE}"))?,
            ),
            UpdateChannel::Beta => self.newest_release(web)?,
        };
        let manifest = read(&manifest, web).map_err(|error| match error {
            UpdateError::Web(WebError::Status(_, 404)) => UpdateError::NoRelease,
            error => error,
        })?;
        self.check_signature(&manifest, &read(&signature, web)?)?;
        self.understand(&manifest, channel)
    }

    fn newest_release(&self, web: &dyn Web) -> Result<(Url, Url), UpdateError> {
        let list = format!(
            "https://api.github.com/repos/{}/releases?per_page=10",
            self.repository
        );
        let list = Url::parse(&list).map_err(|error| UpdateError::Manifest(error.to_string()))?;
        let releases: Vec<Release> = serde_json::from_slice(&read(&list, web)?)
            .map_err(|error| UpdateError::Manifest(error.to_string()))?;
        let mut releases = releases.iter().filter(|release| !release.draft);
        let found = releases
            .find_map(|release| Some((release.address(MANIFEST)?, release.address(SIGNATURE)?)));
        found
            .filter(|(manifest, signature)| self.has(manifest) && self.has(signature))
            .ok_or(UpdateError::NoRelease)
    }

    fn check_signature(&self, message: &[u8], signature: &[u8]) -> Result<(), UpdateError> {
        let signature = std::str::from_utf8(signature).ok();
        let signature = signature.and_then(|text| Base64::decode_vec(text.trim()).ok());
        let signature = signature.ok_or(UpdateError::Signature)?;
        let provider = aws_lc_rs::default_provider();
        let known = provider.signature_verification_algorithms.mapping.iter();
        let ed25519 = known
            .filter(|(scheme, _)| *scheme == SignatureScheme::ED25519)
            .find_map(|(_, algorithms)| algorithms.first());
        ed25519
            .ok_or(UpdateError::Signature)?
            .verify_signature(&self.key, message, &signature)
            .map_err(|_| UpdateError::Signature)
    }

    /// Call it only with bytes whose signature was checked.
    fn understand(&self, manifest: &[u8], channel: UpdateChannel) -> Result<Update, UpdateError> {
        let wrong = UpdateError::Manifest;
        let manifest: Manifest =
            serde_json::from_slice(manifest).map_err(|error| wrong(error.to_string()))?;
        let version: Version = manifest
            .version
            .parse()
            .map_err(|error: crate::NotAVersion| wrong(error.to_string()))?;
        let is_beta = manifest.channel != "stable" || version.is_beta();
        if channel == UpdateChannel::Stable && is_beta {
            return Err(wrong(tr!("{version} is a beta version")));
        }
        let mut platforms = manifest.platforms;
        let package = platforms.remove(&platform());
        let package = package.map(|entry| self.package(entry)).transpose()?;
        Ok(Update {
            page: self.address(&format!("tag/v{version}"))?,
            version,
            released: manifest.released_at,
            notes: manifest.notes,
            package,
        })
    }

    fn package(&self, entry: PackageEntry) -> Result<Package, UpdateError> {
        let sha256 = entry.sha256.to_ascii_lowercase();
        let is_digest = sha256.len() == 64 && sha256.bytes().all(|it| it.is_ascii_hexdigit());
        let problem = if entry.r#type != package_type() {
            tr!("its package is of another kind")
        } else if !self.has(&entry.url) {
            tr!("its package is somewhere else")
        } else if !is_digest || entry.size == 0 {
            tr!("its package cannot be checked")
        } else {
            return Ok(Package {
                address: entry.url,
                sha256,
                size: entry.size,
            });
        };
        Err(UpdateError::Manifest(problem.to_string()))
    }
}

/// The name of this computer's kind in a manifest.
fn platform() -> String {
    let system = match consts::OS {
        "macos" => "darwin",
        "windows" => "win32",
        system => system,
    };
    let processor = match consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        processor => processor,
    };
    format!("{system}-{processor}")
}

fn package_type() -> &'static str {
    match consts::OS {
        "macos" => "zip",
        "windows" => "nsis",
        _ => "appimage",
    }
}

fn read(address: &Url, web: &dyn Web) -> Result<Vec<u8>, UpdateError> {
    let failed = |error: String| WebError::Failed(address.clone(), error);
    let mut bytes = Vec::new();
    let mut body = web.get(address, 0)?.body.take(MOST_BYTES + 1);
    body.read_to_end(&mut bytes)
        .map_err(|error| failed(error.to_string()))?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(failed(tr!("the answer is too large").to_string()).into());
    }
    Ok(bytes)
}
