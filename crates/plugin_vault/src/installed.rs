//! The plugins that lie in the folder of a vault, and which of them are turned on.

use language::tr;
use std::collections::BTreeMap;

use plugin_host::{Manifest, Permission, Permissions, PluginId, PluginKind};
use serde::{Deserialize, Serialize};
use vault::{PathError, StatePath, StatePathError, Vault, VaultPath};

/// Where plugins are installed. When both folders have the same plugin, the first one counts.
const FOLDERS: [(PluginKind, &str); 2] = [
    (PluginKind::Pitaya, ".pitaya/plugins"),
    (PluginKind::Obsidian, ".obsidian/plugins"),
];

/// Plugins of Pitaya had it too before `pitaya.json`.
const OBSIDIAN_MANIFEST: &str = "manifest.json";

/// Belongs to this device, so turning a plugin on here does not turn it on elsewhere.
const LOCAL_STATE: &str = "local.json";

#[derive(Clone, Debug, PartialEq)]
pub struct InstalledPlugin {
    pub kind: PluginKind,
    pub manifest: Manifest,
    pub folder: VaultPath,
}

/// A folder between the plugins that holds none that could run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenPlugin {
    pub folder: VaultPath,
    pub reason: String,
}

/// What a plugin is made of.
pub struct PluginPackage {
    pub kind: PluginKind,
    pub manifest: Manifest,
    /// The text of `main.js`.
    pub source: String,
    /// The text of `styles.css`.
    pub styles: Option<String>,
    /// Where it is installed. The plugin keeps its settings there.
    pub folder: VaultPath,
}

/// What the folders of plugins hold.
#[derive(Default)]
pub struct Found {
    /// By name.
    pub plugins: Vec<InstalledPlugin>,
    pub broken: Vec<BrokenPlugin>,
    pub switches: Switches,
}

/// Which plugins the user turned on, and what each of them may do.
#[derive(Default)]
pub struct Switches {
    turned_on: Vec<String>,
    accepted: Accepted,
}

/// The names of the permissions that the user gave to each plugin that is on. The files of a plugin
/// can change at any time, so what its manifest asks for is no proof of that.
type Accepted = BTreeMap<String, Vec<String>>;

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct LocalState {
    enabled_plugins: Option<Vec<String>>,
    plugin_permissions: Option<Accepted>,
}

impl LocalState {
    fn read(vault: &Vault) -> Result<Self, InstallError> {
        let state = vault.read_state(&StatePath::parse(LOCAL_STATE)?)?;
        Ok(state.unwrap_or_default())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("{}", tr!("{file} cannot be read: {error}", file = .0, error = .1))]
    File(String, vault::Error),
    #[error("{}", tr!("{file} is not valid: {error}", file = .0, error = .1))]
    Manifest(&'static str, serde_json::Error),
    #[error("{}", tr!("It was made for an earlier version of Pitaya. Ask its author for a new \
                       one."))]
    Earlier,
    #[error("{}", tr!("{file} is missing", file = .0))]
    NoCode(String),
    #[error(transparent)]
    Path(#[from] PathError),
    #[error(transparent)]
    StatePath(#[from] StatePathError),
    #[error(transparent)]
    Vault(#[from] vault::Error),
}

impl InstalledPlugin {
    fn read(kind: PluginKind, folder: VaultPath, vault: &Vault) -> Result<Self, InstallError> {
        let name = manifest_file(kind);
        let manifest = match file(&folder, name, vault) {
            Err(InstallError::File(_, vault::Error::NotFound(_)))
                if kind == PluginKind::Pitaya
                    && vault.stat(&folder.resolve(OBSIDIAN_MANIFEST)?).is_ok() =>
            {
                return Err(InstallError::Earlier);
            }
            manifest => manifest?,
        };
        let manifest: Manifest = serde_json::from_slice(&manifest)
            .map_err(|error| InstallError::Manifest(name, error))?;
        let main = main_file(kind, &manifest);
        let code = vault.stat(&folder.resolve(main)?);
        if !code.is_ok_and(|code| !code.is_folder()) {
            return Err(InstallError::NoCode(main.to_owned()));
        }
        Ok(Self {
            kind,
            manifest,
            folder,
        })
    }

    /// Reads the code and the styles.
    pub fn package(&self, vault: &Vault) -> Result<PluginPackage, InstallError> {
        let source = file(&self.folder, main_file(self.kind, &self.manifest), vault)?;
        let styles = match (self.kind, &self.manifest.styles) {
            (PluginKind::Pitaya, None) => None,
            (PluginKind::Pitaya, Some(styles)) => Some(file(&self.folder, styles, vault)?),
            (PluginKind::Obsidian, _) => match file(&self.folder, "styles.css", vault) {
                Err(InstallError::File(_, vault::Error::NotFound(_))) => None,
                styles => Some(styles?),
            },
        };
        let styles = styles.map(|styles| String::from_utf8_lossy(&styles).into_owned());
        Ok(PluginPackage {
            kind: self.kind,
            manifest: self.manifest.clone(),
            source: String::from_utf8_lossy(&source).into_owned(),
            styles,
            folder: self.folder.clone(),
        })
    }

    /// What the plugin may do once it is turned on, in plain words.
    pub fn permission_words(&self) -> String {
        if self.kind == PluginKind::Obsidian {
            return tr!(
                "Obsidian plugins do not say what they use. This one could read, change and \
                 delete everything in this vault, use the network and the clipboard, and open \
                 other apps."
            )
            .to_string();
        }
        if self.manifest.permissions.is_empty() {
            tr!("It asks for no permissions.").to_string()
        } else {
            let list = list(self.manifest.permissions.iter().copied());
            tr!("It asks for these permissions:{list}")
        }
    }

    /// Everything that it gets once the user turns it on.
    pub fn permissions(&self) -> Permissions {
        granted(self.kind, &self.manifest)
    }
}

fn manifest_file(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Obsidian => OBSIDIAN_MANIFEST,
        PluginKind::Pitaya => Manifest::FILE,
    }
}

/// Obsidian does not know the field `main`, so a plugin that has it means something else.
fn main_file(kind: PluginKind, manifest: &Manifest) -> &str {
    match kind {
        PluginKind::Obsidian => "main.js",
        PluginKind::Pitaya => manifest.main_file(),
    }
}

/// What a plugin that is on waits for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unaccepted {
    /// It was turned on without a record of what the user agreed to.
    Everything,
    /// Its manifest asks for more than the user agreed to.
    More(Vec<Permission>),
}

pub fn list(permissions: impl IntoIterator<Item = Permission>) -> String {
    let lines = permissions.into_iter().map(Permission::words);
    lines.map(|words| format!("\n• {words}")).collect()
}

/// What a plugin gets. One of Obsidian declares nothing and gets everything.
pub fn granted(kind: PluginKind, manifest: &Manifest) -> Permissions {
    match kind {
        PluginKind::Obsidian => Permissions::all(),
        PluginKind::Pitaya => {
            let permissions = manifest.permissions.iter().copied();
            permissions.collect()
        }
    }
}

fn file(folder: &VaultPath, name: &str, vault: &Vault) -> Result<Vec<u8>, InstallError> {
    let blob = vault.read_bytes(&folder.resolve(name)?);
    Ok(blob
        .map_err(|error| InstallError::File(name.to_owned(), error))?
        .bytes)
}

impl Found {
    pub fn read(vault: &Vault) -> Self {
        let (mut plugins, mut broken) = (Vec::<InstalledPlugin>::new(), Vec::new());
        for (kind, parent) in FOLDERS {
            let folders = folders_in(parent, vault).unwrap_or_else(|error| {
                broken.extend(VaultPath::parse(parent).map(|folder| BrokenPlugin {
                    folder,
                    reason: error.to_string(),
                }));
                Vec::new()
            });
            for folder in folders {
                match InstalledPlugin::read(kind, folder.clone(), vault) {
                    Ok(plugin) => {
                        let id = &plugin.manifest.id;
                        if !plugins.iter().any(|known| known.manifest.id == *id) {
                            plugins.push(plugin);
                        }
                    }
                    Err(error) => broken.push(BrokenPlugin {
                        folder,
                        reason: error.to_string(),
                    }),
                }
            }
        }
        plugins.sort_by_cached_key(|plugin| plugin.manifest.name.to_lowercase());
        let state = LocalState::read(vault);
        let state = state.inspect_err(|error| log::warn!("no plugin is turned on: {error}"));
        let state = state.unwrap_or_default();
        Self {
            plugins,
            broken,
            switches: Switches {
                turned_on: state.enabled_plugins.unwrap_or_default(),
                accepted: state.plugin_permissions.unwrap_or_default(),
            },
        }
    }
}

fn folders_in(parent: &str, vault: &Vault) -> Result<Vec<VaultPath>, InstallError> {
    let entries = match vault.list(&VaultPath::parse(parent)?) {
        Err(vault::Error::NotFound(_)) => return Ok(Vec::new()),
        entries => entries?,
    };
    let folders = entries.iter();
    let folders = folders.filter(|entry| entry.is_folder() && !entry.name().starts_with('.'));
    Ok(folders.map(|entry| entry.path().clone()).collect())
}

/// Whether paths that changed can have something to do with what is installed in Pitaya's own
/// folder. The vault does not report changes in Obsidian's, so the settings page looks there each
/// time it opens and when the user asks for it.
pub fn are_among_own(paths: &[VaultPath]) -> bool {
    let Ok(folder) = VaultPath::parse(FOLDERS[0].1) else {
        return false;
    };
    let mut paths = paths.iter();
    paths.any(|path| path.is_within(&folder) || folder.is_within(path))
}

impl Switches {
    pub fn is_on(&self, id: &str) -> bool {
        self.turned_on.iter().any(|known| known == id)
    }

    /// What the user has not agreed to yet, for a plugin that is on.
    pub fn unaccepted(&self, plugin: &InstalledPlugin) -> Option<Unaccepted> {
        let Some(accepted) = self.accepted.get(plugin.manifest.id.as_str()) else {
            return Some(Unaccepted::Everything);
        };
        let accepted = Permission::ALL
            .into_iter()
            .filter(|permission| accepted.iter().any(|name| name == permission.name()));
        let missing = plugin.permissions().missing_from(accepted.collect());
        let missing: Vec<_> = missing.collect();
        (!missing.is_empty()).then_some(Unaccepted::More(missing))
    }

    /// Takes the change into memory only.
    pub fn apply(&mut self, switch: &Switch) {
        switch.change(&mut self.turned_on, &mut self.accepted);
    }
}

/// A plugin that the user turns on or off.
#[derive(Clone, Debug)]
pub struct Switch {
    id: PluginId,
    /// The names of what the user agreed to, or `None` to turn the plugin off.
    accepted: Option<Vec<String>>,
}

impl Switch {
    pub fn on(id: PluginId, accepted: Permissions) -> Self {
        let names = accepted.missing_from(Permissions::NONE);
        let names = names.map(|permission| permission.name().to_owned());
        Self {
            id,
            accepted: Some(names.collect()),
        }
    }

    pub fn off(id: PluginId) -> Self {
        Self { id, accepted: None }
    }

    /// Remembers it in the vault.
    pub fn save(&self, vault: &Vault) -> Result<(), InstallError> {
        vault.update_state(&StatePath::parse(LOCAL_STATE)?, |state: &mut LocalState| {
            let turned_on = state.enabled_plugins.get_or_insert_default();
            let permissions = state.plugin_permissions.get_or_insert_default();
            self.change(turned_on, permissions);
        })?;
        Ok(())
    }

    fn change(&self, turned_on: &mut Vec<String>, permissions: &mut Accepted) {
        let id = self.id.as_str();
        turned_on.retain(|known| known != id);
        permissions.remove(id);
        if let Some(accepted) = &self.accepted {
            turned_on.push(id.to_owned());
            permissions.insert(id.to_owned(), accepted.clone());
        }
    }
}
