use std::{collections::BTreeMap, fs};

use marketplace::{Catalog, Entry, EntryId, Kind, Package, PackageError, Web, WebError};
use serde_json::{Value, json};
use tempfile::TempDir;
use url::Url;
use vault::Vault;

const REGISTRY: &str = "https://raw.githubusercontent.com/cortex-md/registry";
const RELEASE: &str = "https://api.github.com/repos/ana/calendar/releases/latest";

/// A web that holds a registry with the plugin and the theme "calendar", and one release for both.
pub struct FakeWeb(BTreeMap<String, Vec<u8>>);

impl Web for FakeWeb {
    fn get(&self, address: &Url, limit: u64) -> Result<Vec<u8>, WebError> {
        let found = self.0.get(address.as_str()).cloned();
        let found = found.ok_or_else(|| WebError::NotFound(address.clone()))?;
        if found.len() as u64 > limit {
            return Err(WebError::TooLarge(address.clone()));
        }
        Ok(found)
    }
}

impl FakeWeb {
    pub fn new() -> Self {
        let list = json!([{ "id": "calendar", "name": "Calendar", "repo": "ana/calendar" }]);
        let mut web = Self(BTreeMap::new());
        web.registry("main/plugins.json", &list);
        web.registry("main/themes.json", &list);
        web.registry("main/blocked.json", &json!([]));
        web
    }

    pub fn registry(&mut self, file: &str, content: &Value) {
        self.0
            .insert(format!("{REGISTRY}/{file}"), content.to_string().into());
    }

    pub fn remove(&mut self, file: &str) {
        self.0.remove(&format!("{REGISTRY}/{file}"));
    }

    /// Releases files. Each has its name, its content and what GitHub says that its digest is.
    pub fn release(&mut self, tag: &str, files: &[(&str, &str, Option<&str>)]) {
        let assets = files.iter().map(|(name, content, digest)| {
            let address = format!("https://github.com/ana/calendar/{tag}/{name}");
            self.0.insert(address.clone(), content.as_bytes().to_vec());
            json!({ "name": name, "browser_download_url": address, "digest": digest })
        });
        let assets: Vec<_> = assets.collect();
        let release = json!({ "tag_name": tag, "assets": assets });
        self.0.insert(RELEASE.into(), release.to_string().into());
    }

    pub fn catalog(&self) -> Catalog {
        Catalog::fetch(self).unwrap()
    }

    pub fn package(&self, kind: Kind) -> Result<Package, PackageError> {
        let catalog = self.catalog();
        Package::fetch(self, calendar(&catalog, kind), &catalog)
    }
}

pub fn calendar(catalog: &Catalog, kind: Kind) -> &Entry {
    let id = EntryId::parse("calendar").unwrap();
    catalog.entry(kind, &id).unwrap()
}

pub fn plugin_manifest(version: &str, main: &str) -> String {
    let manifest = json!({
        "id": "calendar", "name": "Calendar", "version": version, "main": main,
        "permissions": ["vault:read"],
    });
    manifest.to_string()
}

pub struct TestVault {
    pub folder: TempDir,
    pub vault: Vault,
}

impl TestVault {
    pub fn new(files: &[(&str, &str)]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for (path, content) in files {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        let (vault, _) = Vault::open_unwatched(folder.path()).unwrap();
        Self { folder, vault }
    }

    /// The paths and contents of all files below `.pitaya/plugins` or `.pitaya/themes`, and of what
    /// is in the trash.
    pub fn files(&self, kind: Kind) -> Vec<(String, String)> {
        assert!(self.vault.trash().unwrap().is_empty());
        let folder = kind.folder();
        let files = self.vault.config_files(&folder).unwrap();
        let files = files.iter().map(|(path, _)| {
            let content = fs::read_to_string(self.folder.path().join(path.as_str())).unwrap();
            let below = &path.as_str()[folder.as_str().len() + 1..];
            (below.to_owned(), content)
        });
        let mut files: Vec<_> = files.collect();
        files.sort();
        files
    }
}
