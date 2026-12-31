use std::{collections::BTreeMap, fs};

use marketplace::{Catalog, Entry, EntryId, Kind, Package, PackageError, Web, WebError};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use url::Url;
use vault::Vault;

const LISTS: &str = "https://raw.githubusercontent.com/pitaya-md/marketplace/catalog";
const RELEASES: &str = "https://github.com/ana/calendar/releases/download";

/// A web that holds the lists of the marketplace and the releases of one repository.
pub struct FakeWeb {
    files: BTreeMap<String, Vec<u8>>,
    pub lists: TempDir,
}

impl Web for FakeWeb {
    fn get(&self, address: &Url, limit: u64) -> Result<Vec<u8>, WebError> {
        let found = self.files.get(address.as_str()).cloned();
        let found = found.ok_or_else(|| WebError::NotFound(address.clone()))?;
        if found.len() as u64 > limit {
            return Err(WebError::TooLarge(address.clone()));
        }
        Ok(found)
    }
}

/// The plugin "calendar" in the list, with files that were checked.
pub fn item(version: &str, files: &[(&str, &str)]) -> Value {
    let files = files.iter().map(|(name, content)| {
        let digest = Sha256::digest(content);
        let digest: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        json!({ "name": name, "size": content.len(), "sha256": digest })
    });
    json!({
        "kind": "plugin", "id": "calendar", "name": "Calendar", "author": "Ana",
        "description": "", "repository": "ana/calendar", "version": version,
        "tag": format!("v{version}"), "requires": "0.1.0", "permissions": ["vault:read"],
        "files": files.collect::<Vec<_>>(), "publishedAt": "2026-12-31T21:00:00Z",
        "downloads": 1, "available": true,
    })
}

impl FakeWeb {
    pub fn new() -> Self {
        let mut web = Self {
            files: BTreeMap::new(),
            lists: tempfile::tempdir().unwrap(),
        };
        web.items(&[]);
        web.blocks(&json!([]));
        web
    }

    pub fn items(&mut self, items: &[Value]) {
        let list = json!({ "format": 1, "items": items });
        self.put(&format!("{LISTS}/catalog.json"), &list.to_string());
    }

    pub fn blocks(&mut self, blocks: &Value) {
        let list = json!({ "format": 1, "blocks": blocks });
        self.put(&format!("{LISTS}/blocks.json"), &list.to_string());
    }

    pub fn put_newer_format(&mut self) {
        self.put(
            &format!("{LISTS}/catalog.json"),
            r#"{"format":2,"items":[]}"#,
        );
    }

    pub fn lose_blocks(&mut self) {
        self.files.remove(&format!("{LISTS}/blocks.json"));
    }

    fn put(&mut self, address: &str, content: &str) {
        self.files.insert(address.to_owned(), content.into());
    }

    /// Releases files, and lists them as a plugin or as a theme.
    pub fn release(&mut self, kind: Kind, version: &str, files: &[(&str, &str)]) {
        for (name, content) in files {
            self.replace(version, name, content);
        }
        let mut item = item(version, files);
        if kind == Kind::Theme {
            item["kind"] = json!("theme");
            item["permissions"] = json!([]);
        }
        self.items(&[item]);
    }

    /// Changes a file of a release after the marketplace checked it.
    pub fn replace(&mut self, version: &str, name: &str, content: &str) {
        self.put(&format!("{RELEASES}/v{version}/{name}"), content);
    }

    pub fn catalog(&self) -> Catalog {
        Catalog::fetch(self, self.lists.path()).unwrap()
    }

    pub fn package(&self, kind: Kind) -> Result<Package, PackageError> {
        Package::fetch(self, calendar(&self.catalog(), kind), self.lists.path())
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
