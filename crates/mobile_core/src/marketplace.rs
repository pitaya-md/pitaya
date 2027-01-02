use std::{path::PathBuf, sync::Arc};

use ::marketplace::{
    Blocks, Browse, Catalog, Entry, EntryId, GroupKind, HttpWeb, InstallError, InvalidEntryId,
    Kind, ListError, Package, PackageError, Sort, Web, WebError, clean_up, fetch_readme, is_newer,
    uninstall,
};
use parking_lot::{Mutex, RwLock};
use plugin_manifest::Permission;
use vault::VaultPath;

use crate::{CoreError, OpenVault, Problem};

const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The plugins and themes that other people made. It keeps the last lists in a folder of the app.
#[derive(uniffi::Object)]
pub struct Marketplace {
    web: Box<dyn Web>,
    folder: PathBuf,
    /// Empty until a list was read. Nothing can be installed from it then.
    catalog: RwLock<Arc<Catalog>>,
    /// Held while the files of a plugin or theme change.
    turn: Mutex<()>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ItemKind {
    Plugin,
    Theme,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ItemOrder {
    Downloads,
    Recent,
    Name,
}

/// A plugin or theme that is in a vault, as its manifest says.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct InstalledItem {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    pub version: String,
    /// What the settings call a theme. `None` for a plugin.
    pub theme: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ItemGroupKind {
    Updates,
    Installed,
    Available,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ItemGroup {
    pub kind: ItemGroupKind,
    pub items: Vec<MarketplaceItem>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct MarketplaceItem {
    pub id: String,
    pub name: String,
    pub author: String,
    pub description: String,
    /// `None` for what is only in the vault.
    pub listing: Option<ItemListing>,
    pub installed: Option<InstalledItem>,
    /// The version to update to.
    pub update: Option<String>,
    /// Whether the version in the list can be installed.
    pub can_install: bool,
    /// Why the installed version is blocked, or why nothing can be installed.
    pub refusal: Option<String>,
    /// What was taken back of an item that is not blocked itself.
    pub taken_back: Vec<TakenBack>,
}

/// The version that the marketplace checked.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ItemListing {
    pub version: String,
    /// The page of the repository.
    pub source: String,
    /// The version of Pitaya that it needs.
    pub requires: String,
    pub is_supported: bool,
    /// What a plugin asks for, in plain words.
    pub permissions: Vec<String>,
    /// In milliseconds since 1970.
    pub published: f64,
    pub downloads: f64,
    /// Whether the author still has the files.
    pub is_available: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct TakenBack {
    pub versions: Vec<String>,
    pub reason: String,
}

/// A plugin or theme that must not run.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct BlockedItem {
    pub id: String,
    pub reason: String,
    /// `None` stands for all versions.
    pub versions: Option<Vec<String>>,
}

#[uniffi::export]
impl Marketplace {
    #[uniffi::constructor]
    pub fn new(folder: &str) -> Self {
        Self::with(Box::new(HttpWeb::new()), folder.into())
    }

    /// Takes the lists of the last time, unless there are newer ones. Returns whether there is a
    /// list.
    pub fn open_saved(&self) -> bool {
        if self.has_list() {
            return true;
        }
        let Ok(saved) = Catalog::saved(&self.folder) else {
            return false;
        };
        let mut catalog = self.catalog.write();
        if **catalog == Catalog::default() {
            *catalog = Arc::new(saved);
        }
        true
    }

    /// Reads the lists from the web. Without an answer, the ones from before stay.
    pub fn refresh(&self) -> Result<(), CoreError> {
        let catalog = Catalog::fetch(&*self.web, &self.folder)?;
        *self.catalog.write() = Arc::new(catalog);
        Ok(())
    }

    /// What was blocked the last time. `None` before the first time.
    pub fn saved_blocks(&self) -> Option<Vec<BlockedItem>> {
        Some(blocked_items(&Blocks::saved(&self.folder).ok()?))
    }

    pub fn refresh_blocks(&self) -> Result<Vec<BlockedItem>, CoreError> {
        Ok(blocked_items(&Blocks::fetch(&*self.web, &self.folder)?))
    }

    /// What `vault` has. A folder that holds something else is left out.
    pub fn installed(
        &self,
        vault: &OpenVault,
        kind: ItemKind,
    ) -> Result<Vec<InstalledItem>, CoreError> {
        let _turn = self.turn.lock();
        let places = places(vault, kind)?;
        Ok(places.into_iter().map(|(_, item)| item).collect())
    }

    /// What a person can see, without empty groups. What `vault` has shows also when the marketplace
    /// does not have it.
    pub fn browse(
        &self,
        vault: Option<Arc<OpenVault>>,
        kind: ItemKind,
        query: &str,
        order: ItemOrder,
    ) -> Result<Vec<ItemGroup>, CoreError> {
        let catalog = self.catalog.read().clone();
        let installed = self.installed_in(vault, kind)?;
        let entries: Vec<_> = installed
            .iter()
            .filter_map(|item| item.entry(kind.into()))
            .collect();
        let browse = Browse {
            kind: kind.into(),
            query,
            sort: order.into(),
            installed: &entries,
        };
        let found = |id: &EntryId| installed.iter().find(|item| item.id == id.as_str());
        let groups = catalog.browse(&browse, |id| Some(found(id)?.version.clone()));
        let groups = groups.iter().map(|group| {
            let items = group.entries.iter();
            let items =
                items.map(|entry| MarketplaceItem::new(&catalog, entry, found(&entry.id).cloned()));
            ItemGroup {
                kind: group.kind.into(),
                items: items.collect(),
            }
        });
        Ok(groups.collect())
    }

    /// `None` for what is neither in the list nor in `vault`.
    pub fn item(
        &self,
        vault: Option<Arc<OpenVault>>,
        kind: ItemKind,
        id: &str,
    ) -> Result<Option<MarketplaceItem>, CoreError> {
        let catalog = self.catalog.read().clone();
        let mut installed = self.installed_in(vault, kind)?.into_iter();
        let installed = installed.find(|item| item.id == id);
        let own = installed.as_ref().and_then(|item| item.entry(kind.into()));
        let listed = catalog.entry(kind.into(), &EntryId::parse(id)?);
        let entry = listed.or(own.as_ref());
        Ok(entry.map(|entry| MarketplaceItem::new(&catalog, entry, installed)))
    }

    /// The README of the version in the list, with whole links. `None` when it has none.
    pub fn readme(&self, kind: ItemKind, id: &str) -> Result<Option<String>, CoreError> {
        let entry = self.listed(kind, id)?;
        let Some(listing) = &entry.listing else {
            return Ok(None);
        };
        Ok(fetch_readme(&*self.web, listing)?)
    }

    /// Installs the version in the list, or updates to it. What a plugin keeps in its folder stays.
    /// The plugin must not run meanwhile.
    pub fn install(&self, vault: &OpenVault, kind: ItemKind, id: &str) -> Result<(), CoreError> {
        let entry = self.listed(kind, id)?;
        let package = Package::fetch(&*self.web, &entry, &self.folder)?;
        let _turn = self.turn.lock();
        let folder = match place(vault, kind, id)? {
            Some(folder) => folder,
            None => entry.id.folder(kind.into())?,
        };
        Ok(package.install(vault.vault(), &folder)?)
    }

    /// Deletes a plugin or theme for good, with everything in its folder.
    pub fn uninstall(&self, vault: &OpenVault, kind: ItemKind, id: &str) -> Result<(), CoreError> {
        let _turn = self.turn.lock();
        match place(vault, kind, id)? {
            Some(folder) => Ok(uninstall(vault.vault(), &folder)?),
            None => Ok(()),
        }
    }

    /// Ends what a crash interrupted. Returns whether something changed.
    pub fn clean_up(&self, vault: &OpenVault) -> Result<bool, CoreError> {
        let _turn = self.turn.lock();
        Ok(clean_up(vault.vault())?)
    }
}

/// What permissions of a manifest let a plugin do, in plain words. One that this version does not know
/// keeps its name.
#[uniffi::export]
pub fn permission_words(names: Vec<String>) -> Vec<String> {
    let words = |name: String| {
        let mut all = Permission::ALL.into_iter();
        let known = all.find(|permission| permission.name() == name);
        known.map_or(name, |permission| permission.words().to_string())
    };
    names.into_iter().map(words).collect()
}

impl Marketplace {
    fn with(web: Box<dyn Web>, folder: PathBuf) -> Self {
        Self {
            web,
            folder,
            catalog: RwLock::default(),
            turn: Mutex::default(),
        }
    }

    fn has_list(&self) -> bool {
        **self.catalog.read() != Catalog::default()
    }

    fn installed_in(
        &self,
        vault: Option<Arc<OpenVault>>,
        kind: ItemKind,
    ) -> Result<Vec<InstalledItem>, CoreError> {
        vault.map_or(Ok(Vec::new()), |vault| self.installed(&vault, kind))
    }

    fn listed(&self, kind: ItemKind, id: &str) -> Result<Entry, CoreError> {
        let id = EntryId::parse(id)?;
        let catalog = self.catalog.read();
        let entry = catalog.entry(kind.into(), &id).cloned();
        entry.ok_or_else(|| CoreError::Failed {
            problem: Problem::NotFound,
            reason: format!("The marketplace does not have {id}"),
        })
    }
}

/// Where everything of a kind is that `vault` has.
fn places(vault: &OpenVault, kind: ItemKind) -> Result<Vec<(VaultPath, InstalledItem)>, CoreError> {
    let entries = match vault.vault().list(&Kind::from(kind).folder()) {
        Err(vault::Error::NotFound(_)) => return Ok(Vec::new()),
        entries => entries?,
    };
    let folders = entries.iter();
    let folders = folders.filter(|entry| entry.is_folder() && !entry.name().starts_with('.'));
    let places = folders.filter_map(|entry| {
        let item = InstalledItem::read(vault, kind, entry.path())
            .inspect_err(|error| log::warn!("{}: {error}", entry.path().as_str()))
            .ok()?;
        Some((entry.path().clone(), item))
    });
    Ok(places.collect())
}

fn place(vault: &OpenVault, kind: ItemKind, id: &str) -> Result<Option<VaultPath>, CoreError> {
    let mut places = places(vault, kind)?.into_iter();
    let place = places.find(|(_, item)| item.id == id);
    Ok(place.map(|(folder, _)| folder))
}

fn blocked_items(blocks: &Blocks) -> Vec<BlockedItem> {
    let items = blocks.iter().map(|blocked| BlockedItem {
        id: blocked.id.clone(),
        reason: blocked.reason.clone(),
        versions: blocked.versions.clone(),
    });
    items.collect()
}

impl InstalledItem {
    fn read(vault: &OpenVault, kind: ItemKind, folder: &VaultPath) -> Result<Self, CoreError> {
        let invalid = |error: &dyn std::error::Error| CoreError::new(Problem::Other, error);
        match kind {
            ItemKind::Plugin => {
                let file = folder.resolve(plugin_manifest::Manifest::FILE)?;
                let source = vault.vault().read_bytes(&file)?;
                let manifest: plugin_manifest::Manifest =
                    serde_json::from_slice(&source.bytes).map_err(|error| invalid(&error))?;
                Ok(Self {
                    id: manifest.id.to_string(),
                    name: manifest.name,
                    author: manifest.author,
                    description: manifest.description,
                    version: manifest.version,
                    theme: None,
                })
            }
            ItemKind::Theme => {
                let folder = vault.vault().locate(folder)?;
                let source = theme::Manifest::read_in(&folder).map_err(|error| invalid(&error))?;
                let manifest = theme::Manifest::parse(&source).map_err(|error| invalid(&error))?;
                Ok(Self {
                    id: manifest.id.to_string(),
                    name: manifest.display_name.to_string(),
                    author: manifest.author.to_string(),
                    description: String::new(),
                    version: manifest.version.to_string(),
                    theme: Some(manifest.name.to_string()),
                })
            }
        }
    }

    fn entry(&self, kind: Kind) -> Option<Entry> {
        Some(Entry::installed(
            kind,
            EntryId::parse(&self.id).ok()?,
            self.name.clone(),
            self.author.clone(),
            self.description.clone(),
        ))
    }
}

impl MarketplaceItem {
    fn new(catalog: &Catalog, entry: &Entry, installed: Option<InstalledItem>) -> Self {
        let listed = catalog.check_listed(entry);
        let can_install = listed.is_ok();
        let version = installed.as_ref().map(|item| item.version.as_str());
        let refusal = match version {
            Some(version) => catalog.check(entry, version),
            None => listed,
        };
        let update = version.and_then(|version| catalog.update(entry, version));
        let taken_back = catalog.blocked(entry).filter_map(|blocked| {
            Some(TakenBack {
                versions: blocked.versions.clone()?,
                reason: blocked.reason.clone(),
            })
        });
        Self {
            id: entry.id.to_string(),
            name: entry.name.clone(),
            author: entry.author.clone(),
            description: entry.description.clone(),
            listing: entry.listing.as_ref().map(ItemListing::from),
            update: update.map(str::to_owned),
            installed,
            can_install,
            taken_back: match refusal {
                Ok(()) => taken_back.collect(),
                Err(_) => Vec::new(),
            },
            refusal: refusal.err().map(|refusal| refusal.to_string()),
        }
    }
}

impl From<&::marketplace::Listing> for ItemListing {
    fn from(listing: &::marketplace::Listing) -> Self {
        let words = listing.permissions.iter();
        Self {
            version: listing.version.clone(),
            source: listing.repository.page(),
            requires: listing.requires.clone(),
            is_supported: !is_newer(&listing.requires, APP_VERSION),
            permissions: words
                .map(|permission| permission.words().to_string())
                .collect(),
            published: listing.published_at.as_millisecond() as f64,
            downloads: listing.downloads as f64,
            is_available: listing.is_available,
        }
    }
}

impl From<ItemKind> for Kind {
    fn from(kind: ItemKind) -> Self {
        match kind {
            ItemKind::Plugin => Self::Plugin,
            ItemKind::Theme => Self::Theme,
        }
    }
}

impl From<ItemOrder> for Sort {
    fn from(order: ItemOrder) -> Self {
        match order {
            ItemOrder::Downloads => Self::Downloads,
            ItemOrder::Recent => Self::Recent,
            ItemOrder::Name => Self::Name,
        }
    }
}

impl From<GroupKind> for ItemGroupKind {
    fn from(kind: GroupKind) -> Self {
        match kind {
            GroupKind::Updates => Self::Updates,
            GroupKind::Installed => Self::Installed,
            GroupKind::Available => Self::Available,
        }
    }
}

impl From<WebError> for CoreError {
    fn from(error: WebError) -> Self {
        let problem = match &error {
            WebError::Failed(..) => Problem::Offline,
            WebError::TooManyRequests => Problem::Busy,
            _ => Problem::Other,
        };
        Self::new(problem, &error)
    }
}

impl From<ListError> for CoreError {
    fn from(error: ListError) -> Self {
        match error {
            ListError::Web(error) => error.into(),
            error => Self::new(Problem::Other, &error),
        }
    }
}

impl From<PackageError> for CoreError {
    fn from(error: PackageError) -> Self {
        match error {
            PackageError::Web(error) => error.into(),
            error => Self::new(Problem::Other, &error),
        }
    }
}

impl From<InstallError> for CoreError {
    fn from(error: InstallError) -> Self {
        match error {
            InstallError::Vault(error) => error.into(),
            error => Self::new(Problem::Other, &error),
        }
    }
}

impl From<InvalidEntryId> for CoreError {
    fn from(error: InvalidEntryId) -> Self {
        Self::new(Problem::Other, &error)
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, fs, path::Path};

    use pretty_assertions::assert_eq;
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use url::Url;

    use super::*;

    const LISTS: &str = "https://raw.githubusercontent.com/pitaya-md/marketplace/catalog";
    const RELEASE: &str = "https://github.com/ana/calendar/releases/download/v2.0.0";

    struct FakeWeb(HashMap<String, String>);

    impl Web for FakeWeb {
        fn get(&self, address: &Url, _: u64) -> Result<Vec<u8>, WebError> {
            let found = self.0.get(address.as_str());
            let found = found.ok_or_else(|| WebError::NotFound(address.clone()))?;
            Ok(found.clone().into_bytes())
        }
    }

    fn manifest(version: &str) -> String {
        json!({ "id": "calendar", "name": "Calendar", "version": version, "main": "main.js" })
            .to_string()
    }

    fn write(root: &Path, path: &str, content: &str) {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn an_update_goes_where_the_plugin_is_and_keeps_its_settings() {
        let files = [
            ("pitaya.json", manifest("2.0.0")),
            ("main.js", "new".into()),
        ];
        let listed = files.iter().map(|(name, content)| {
            let digest: String = Sha256::digest(content)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            json!({ "name": name, "size": content.len(), "sha256": digest })
        });
        let item = json!({
            "kind": "plugin", "id": "calendar", "name": "Calendar", "author": "Ana",
            "description": "", "repository": "ana/calendar", "version": "2.0.0", "tag": "v2.0.0",
            "requires": "0.1.0", "permissions": ["network"], "files": listed.collect::<Vec<_>>(),
            "publishedAt": "2026-12-31T21:00:00Z", "downloads": 1, "available": true,
        });
        let blocked = json!({ "id": "other", "reason": "It reads secrets.", "versions": null });
        let mut web = HashMap::from([
            (
                format!("{LISTS}/catalog.json"),
                json!({ "format": 1, "items": [item] }).to_string(),
            ),
            (
                format!("{LISTS}/blocks.json"),
                json!({ "format": 1, "blocks": [blocked] }).to_string(),
            ),
        ]);
        web.extend(files.map(|(name, content)| (format!("{RELEASE}/{name}"), content)));

        let (folder, lists) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = folder.path();
        write(root, ".pitaya/plugins/mine/pitaya.json", &manifest("1.0.0"));
        write(root, ".pitaya/plugins/mine/main.js", "old");
        write(root, ".pitaya/plugins/mine/settings.json", "{}");
        let vault = Arc::new(OpenVault::new(root.to_str().unwrap()).unwrap());
        let marketplace = Marketplace::with(Box::new(FakeWeb(web)), lists.path().into());
        assert_eq!(marketplace.saved_blocks(), None);
        marketplace.refresh().unwrap();
        assert_eq!(marketplace.saved_blocks().unwrap()[0].id, "other");

        let browse = || {
            let (vault, kind) = (Some(vault.clone()), ItemKind::Plugin);
            let groups = marketplace.browse(vault, kind, "", ItemOrder::Name);
            groups.unwrap()
        };
        let groups = browse();
        assert_eq!(groups[0].kind, ItemGroupKind::Updates);
        let found = &groups[0].items[0];
        assert_eq!(found.update.as_deref(), Some("2.0.0"));
        let permissions = &found.listing.as_ref().unwrap().permissions;
        assert_eq!(permissions, &["Use the network"]);

        let kind = ItemKind::Plugin;
        marketplace.install(&vault, kind, "calendar").unwrap();
        let read = |name| fs::read_to_string(root.join(".pitaya/plugins/mine").join(name));
        assert_eq!(read("main.js").unwrap(), "new");
        assert_eq!(read("settings.json").unwrap(), "{}");
        assert_eq!(browse()[0].kind, ItemGroupKind::Installed);

        marketplace.uninstall(&vault, kind, "calendar").unwrap();
        assert_eq!(browse()[0].kind, ItemGroupKind::Available);
        assert!(!root.join(".pitaya/plugins/mine").exists());
    }
}
