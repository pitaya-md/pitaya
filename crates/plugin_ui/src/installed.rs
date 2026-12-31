//! The plugins that lie in the folder of a vault, and which of them are turned on.

use std::{
    collections::{BTreeMap, HashSet},
    mem,
    rc::Rc,
};

use futures::{FutureExt, future::Shared};
use gpui::{App, AppContext, Context, Global, Task};
use plugin_host::{Manifest, Permission, Permissions, PluginId, PluginKind};
use serde::{Deserialize, Serialize};
use settings_ui::DeviceConfig;
use ui::{Toast, ToastKind};
use vault::{PathError, StatePath, StatePathError, Vault, VaultPath};

use crate::plugins::{PluginPackage, Plugins};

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

/// Says why a version of a plugin was taken back, if it was. One that is set later holds at once in
/// every open vault.
pub struct BlockedPlugins(Rc<ReasonOf>);

type ReasonOf = dyn Fn(&PluginId, &str) -> Option<String>;

impl BlockedPlugins {
    /// `reason` gets the id and the version of a plugin.
    pub fn new(reason: impl Fn(&PluginId, &str) -> Option<String> + 'static) -> Self {
        Self(Rc::new(reason))
    }
}

impl Global for BlockedPlugins {}

/// Why a plugin may not run, whatever the user wants. The marketplace has no plugins of Obsidian.
pub fn blocked_reason(plugin: &InstalledPlugin, cx: &App) -> Option<String> {
    let blocked = cx.try_global::<BlockedPlugins>()?;
    let manifest = &plugin.manifest;
    (plugin.kind == PluginKind::Pitaya)
        .then(|| (blocked.0)(&manifest.id, &manifest.version))
        .flatten()
}

/// What is known about the folders of plugins.
pub(crate) struct Installed {
    plugins: Vec<InstalledPlugin>,
    broken: Vec<BrokenPlugin>,
    turned_on: Vec<String>,
    accepted: Accepted,
    looking: Task<()>,
    has_looked: bool,
    /// The plugins that start because the vault opens.
    pub(crate) opening: HashSet<PluginId>,
    /// The plugins whose files change now. They do not start meanwhile.
    changing: Vec<PluginId>,
    /// The plugins that the user knows are blocked.
    told_blocked: HashSet<PluginId>,
    /// Everyone who reads the switches waits for it, and so does the end of the app.
    pub(crate) saving: Shared<Task<()>>,
}

impl Default for Installed {
    fn default() -> Self {
        Self {
            plugins: Vec::new(),
            broken: Vec::new(),
            turned_on: Vec::new(),
            accepted: Accepted::new(),
            looking: Task::ready(()),
            has_looked: false,
            opening: HashSet::new(),
            changing: Vec::new(),
            told_blocked: HashSet::new(),
            saving: Task::ready(()).shared(),
        }
    }
}

struct Found {
    plugins: Vec<InstalledPlugin>,
    broken: Vec<BrokenPlugin>,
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
enum InstallError {
    #[error("{0} cannot be read: {1}")]
    File(String, vault::Error),
    #[error("{0} is not valid: {1}")]
    Manifest(&'static str, serde_json::Error),
    #[error("It was made for an earlier version of Pitaya. Ask its author for a new one.")]
    Earlier,
    #[error("{0} is missing")]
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

    fn package(&self, vault: &Vault) -> Result<PluginPackage, InstallError> {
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
            return "Obsidian plugins do not say what they use. This one could read, change and \
                    delete everything in this vault, use the network and the clipboard, and open \
                    other apps."
                .to_owned();
        }
        if self.manifest.permissions.is_empty() {
            "It asks for no permissions.".to_owned()
        } else {
            let list = list(self.manifest.permissions.iter().copied());
            format!("It asks for these permissions:{list}")
        }
    }

    /// Everything that it gets once the user turns it on.
    pub(crate) fn permissions(&self) -> Permissions {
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
pub(crate) enum Unaccepted {
    /// It was turned on without a record of what the user agreed to.
    Everything,
    /// Its manifest asks for more than the user agreed to.
    More(Vec<Permission>),
}

pub(crate) fn list(permissions: impl IntoIterator<Item = Permission>) -> String {
    let lines = permissions.into_iter().map(words);
    lines.map(|words| format!("\n• {words}")).collect()
}

/// What a plugin gets. One of Obsidian declares nothing and gets everything.
pub(crate) fn granted(kind: PluginKind, manifest: &Manifest) -> Permissions {
    match kind {
        PluginKind::Obsidian => Permissions::all(),
        PluginKind::Pitaya => {
            let permissions = manifest.permissions.iter().copied();
            permissions.collect()
        }
    }
}

/// What a permission lets a plugin do.
pub fn words(permission: Permission) -> &'static str {
    match permission {
        Permission::VaultRead => "Read vault files",
        Permission::VaultWrite => "Write vault files",
        Permission::VaultDelete => "Delete vault files",
        Permission::VaultWatch => "Watch vault changes",
        Permission::EditorRead => "Read active editor",
        Permission::EditorWrite => "Write editor content",
        Permission::WorkspaceTabs => "Open workspace tabs",
        Permission::ThemeRead => "Read active theme",
        Permission::BookmarksRead => "Read bookmarks",
        Permission::BookmarksWrite => "Update bookmarks",
        Permission::Data => "Store plugin data",
        Permission::Notifications => "Send notifications",
        Permission::Network => "Use the network",
        Permission::Clipboard => "Use the clipboard",
        Permission::External => "Open links in other apps",
        Permission::Secrets => "Store secrets of its own",
        Permission::PluginsRead => "See which other plugins are on",
        Permission::Workers => "Run its own code in the background",
    }
}

fn file(folder: &VaultPath, name: &str, vault: &Vault) -> Result<Vec<u8>, InstallError> {
    let blob = vault.read_bytes(&folder.resolve(name)?);
    Ok(blob
        .map_err(|error| InstallError::File(name.to_owned(), error))?
        .bytes)
}

impl Found {
    fn read(vault: &Vault) -> Self {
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
            turned_on: state.enabled_plugins.unwrap_or_default(),
            accepted: state.plugin_permissions.unwrap_or_default(),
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
pub(crate) fn are_among_own(paths: &[VaultPath]) -> bool {
    let Ok(folder) = VaultPath::parse(FOLDERS[0].1) else {
        return false;
    };
    let mut paths = paths.iter();
    paths.any(|path| path.is_within(&folder) || folder.is_within(path))
}

/// Whether plugins may run on this device at all.
pub fn are_allowed(cx: &App) -> bool {
    cx.has_global::<DeviceConfig>() && DeviceConfig::get(cx).plugins.allow_community
}

/// Turning plugins on and off.
impl Plugins {
    /// The plugins in the folder of the vault, by name.
    pub fn installed(&self) -> &[InstalledPlugin] {
        &self.installed.plugins
    }

    pub fn broken(&self) -> &[BrokenPlugin] {
        &self.installed.broken
    }

    /// Whether the user turned the plugin on. It does not run while no plugin may.
    pub fn is_on(&self, id: &PluginId) -> bool {
        let mut turned_on = self.installed.turned_on.iter();
        turned_on.any(|known| known == id.as_str())
    }

    /// What the user has not agreed to yet, for a plugin that is on.
    pub(crate) fn unaccepted(&self, plugin: &InstalledPlugin) -> Option<Unaccepted> {
        let Some(accepted) = self.installed.accepted.get(plugin.manifest.id.as_str()) else {
            return Some(Unaccepted::Everything);
        };
        let accepted = Permission::ALL
            .into_iter()
            .filter(|permission| accepted.iter().any(|name| name == permission.name()));
        let missing = plugin.permissions().missing_from(accepted.collect());
        let missing: Vec<_> = missing.collect();
        (!missing.is_empty()).then_some(Unaccepted::More(missing))
    }

    /// Looks into the folders of plugins, and starts what is turned on and does not run yet.
    pub fn look_for_plugins(&mut self, cx: &mut Context<Self>) {
        let vault = self.vault_files().clone();
        let saved = self.installed.saving.clone();
        self.installed.looking = cx.spawn(async move |this, cx| {
            saved.await;
            let found = cx
                .background_spawn(async move { Found::read(&vault) })
                .await;
            this.update(cx, |this, cx| {
                let waited = this.waiting(cx);
                let gone = mem::replace(&mut this.installed.plugins, found.plugins);
                let known = mem::replace(&mut this.installed.broken, found.broken);
                this.installed.turned_on = found.turned_on;
                this.installed.accepted = found.accepted;
                for plugin in gone {
                    if !this.is_installed(&plugin.manifest.id) {
                        this.stop(&plugin.manifest.id, cx);
                    }
                }
                if !mem::replace(&mut this.installed.has_looked, true) {
                    let plugins = this.installed.plugins.iter();
                    this.installed.opening = plugins
                        .map(|it| it.manifest.id.clone())
                        .filter(|id| are_allowed(cx) && this.is_on(id))
                        .collect();
                }
                this.follow_switches(cx);
                let waiting = this.waiting(cx);
                if waiting.iter().any(|name| !waited.contains(name)) {
                    let text = format!(
                        "Waiting for your permission in Settings, Plugins: {}",
                        waiting.join(", ")
                    );
                    this.show_toast(Toast::new(ToastKind::Info, text), cx);
                }
                this.tell_what_broke(&known, cx);
                cx.notify();
            })
            .ok();
        });
    }

    /// A plugin that is on and can no longer run would otherwise be gone without a word.
    fn tell_what_broke(&self, known: &[BrokenPlugin], cx: &mut Context<Self>) {
        let Installed {
            broken, turned_on, ..
        } = &self.installed;
        let new = broken.iter().filter(|broken| !known.contains(broken));
        for broken in new {
            let name = broken.folder.name();
            if are_allowed(cx) && turned_on.iter().any(|id| id == name) {
                let title = format!("{name} does not run");
                let toast = Toast::new(ToastKind::Error, title).description(broken.reason.clone());
                self.show_toast(toast, cx);
            }
        }
    }

    /// The names of the plugins that are on but wait for the user to agree.
    fn waiting(&self, cx: &App) -> Vec<String> {
        let plugins = self.installed.plugins.iter().filter(|plugin| {
            are_allowed(cx)
                && self.is_on(&plugin.manifest.id)
                && self.unaccepted(plugin).is_some()
                && blocked_reason(plugin, cx).is_none()
        });
        plugins.map(|plugin| plugin.manifest.name.clone()).collect()
    }

    fn is_installed(&self, id: &PluginId) -> bool {
        let mut plugins = self.installed.plugins.iter();
        plugins.any(|plugin| plugin.manifest.id == *id)
    }

    /// Starts and stops plugins until those run that should.
    pub(crate) fn follow_switches(&mut self, cx: &mut Context<Self>) {
        let are_allowed = are_allowed(cx);
        for plugin in self.installed.plugins.clone() {
            let id = plugin.manifest.id.clone();
            let is_accepted = self.unaccepted(&plugin).is_none();
            let is_wanted = are_allowed && self.is_on(&id);
            let blocked = blocked_reason(&plugin, cx);
            if !is_wanted || !is_accepted || blocked.is_some() {
                self.stop(&id, cx);
                if let Some(reason) = blocked.filter(|_| is_wanted) {
                    self.tell_blocked(&plugin, reason, cx);
                }
            } else if self.state(&id).is_none() && !self.installed.changing.contains(&id) {
                self.start_installed(&id, cx);
            }
        }
    }

    fn tell_blocked(&mut self, plugin: &InstalledPlugin, reason: String, cx: &mut Context<Self>) {
        let id = plugin.manifest.id.clone();
        if self.workspace.is_none() || !self.installed.told_blocked.insert(id) {
            return;
        }
        let title = format!("{} was blocked and does not run", plugin.manifest.name);
        self.show_toast(Toast::new(ToastKind::Error, title).description(reason), cx);
    }

    /// Reads a plugin and starts it, or starts it again after it failed.
    pub fn start_installed(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        let mut plugins = self.installed.plugins.iter();
        let Some(plugin) = plugins.find(|plugin| plugin.manifest.id == *id) else {
            return;
        };
        let (plugin, vault) = (plugin.clone(), self.vault_files().clone());
        cx.spawn(async move |this, cx| {
            let id = plugin.manifest.id.clone();
            let name = plugin.manifest.name.clone();
            let package = cx.background_spawn({
                let plugin = plugin.clone();
                async move { plugin.package(&vault) }
            });
            let package = package.await;
            this.update(cx, |this, cx| {
                let is_accepted = this.unaccepted(&plugin).is_none();
                let is_changing = this.installed.changing.contains(&id);
                let is_blocked = blocked_reason(&plugin, cx).is_some();
                let is_wanted = are_allowed(cx) && this.is_on(&id);
                if !is_wanted || !is_accepted || is_changing || is_blocked {
                    return;
                }
                match package {
                    Ok(package) => this.start(package, cx),
                    Err(error) => {
                        let text = format!("{name} did not start: {error}");
                        this.show_toast(Toast::new(ToastKind::Error, text), cx);
                    }
                }
            })
            .ok();
        })
        .detach();
    }

    /// Changes the files of a plugin while it does not run, and looks at the folders again.
    pub fn change_files<R: Send + 'static>(
        &mut self,
        id: &PluginId,
        change: impl FnOnce(&Vault) -> R + Send + 'static,
        cx: &mut Context<Self>,
    ) -> Task<R> {
        self.installed.changing.push(id.clone());
        let ended = self.end(id, cx);
        let (id, vault) = (id.clone(), self.vault_files().clone());
        cx.spawn(async move |this, cx| {
            ended.await;
            let changed = cx.background_spawn(async move { change(&vault) }).await;
            this.update(cx, |this, cx| {
                let changing = &mut this.installed.changing;
                if let Some(index) = changing.iter().position(|changing| *changing == id) {
                    changing.swap_remove(index);
                }
                this.look_for_plugins(cx);
            })
            .ok();
            changed
        })
    }

    /// Turns a plugin on, or lets one that is on do more, and remembers what the user agreed to.
    pub fn turn_on(&mut self, id: &PluginId, accepted: Permissions, cx: &mut Context<Self>) {
        let names = accepted.missing_from(Permissions::NONE);
        let names = names.map(|permission| permission.name().to_owned());
        self.switch(id, Some(names.collect()), cx);
    }

    /// Turns a plugin off and remembers it.
    pub fn turn_off(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        self.switch(id, None, cx);
    }

    fn switch(&mut self, id: &PluginId, accepted: Option<Vec<String>>, cx: &mut Context<Self>) {
        let installed = &mut self.installed;
        switch(
            &mut installed.turned_on,
            &mut installed.accepted,
            id,
            accepted.as_ref(),
        );
        self.follow_switches(cx);
        cx.notify();

        let (id, vault) = (id.clone(), self.vault_files().clone());
        let before = self.installed.saving.clone();
        let saving = cx.spawn(async move |this, cx| {
            before.await;
            let saved = cx.background_spawn(async move {
                vault.update_state(&StatePath::parse(LOCAL_STATE)?, |state: &mut LocalState| {
                    let turned_on = state.enabled_plugins.get_or_insert_default();
                    let permissions = state.plugin_permissions.get_or_insert_default();
                    switch(turned_on, permissions, &id, accepted.as_ref());
                })?;
                Ok::<_, InstallError>(())
            });
            if let Err(error) = saved.await {
                this.update(cx, |this, cx| {
                    let text = format!("The vault did not keep which plugins are on: {error}");
                    this.show_toast(Toast::new(ToastKind::Error, text), cx);
                })
                .ok();
            }
        });
        self.installed.saving = saving.shared();
    }
}

/// `accepted` is `None` to turn the plugin off.
fn switch(
    turned_on: &mut Vec<String>,
    permissions: &mut Accepted,
    id: &PluginId,
    accepted: Option<&Vec<String>>,
) {
    turned_on.retain(|known| known != id.as_str());
    permissions.remove(id.as_str());
    if let Some(accepted) = accepted {
        turned_on.push(id.as_str().to_owned());
        permissions.insert(id.as_str().to_owned(), accepted.clone());
    }
}
