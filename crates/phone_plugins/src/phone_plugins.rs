//! The plugins of the vault that is open on a phone: which run, and the answers to what they ask.
//! It knows no screen. The app around it implements [`App`].
//!
//! The calls that start or end plugins wait for the code of the plugins, so they belong on a thread
//! that draws nothing.

mod app;
mod host;
mod queue;
mod running;
#[cfg(test)]
mod tests;

use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use css::Stylesheet;
use notes_index::Snapshot;
use parking_lot::Mutex;
use plugin_host::{
    FormFactor, HostEvent, Limits, Manifest, OperatingSystem, Permissions, Platform, Plugin,
    PluginError, PluginId, PluginKind, PluginSpec, SpawnError, VaultPath, Viewport,
};
use plugin_looks::read_styles;
use plugin_vault::{
    Files, Found, InstallError, InstalledPlugin, Notes, PluginPackage, Storage, Switch, Unaccepted,
    Web, plugin_bookmarks, plugin_path, vault_change,
};
use vault::{Change, Vault};

pub use app::App;
use host::{PhoneHost, Shared};
use queue::Queue;
use running::Running;

/// How long the code of a plugin may take to end.
const FAREWELL: Duration = Duration::from_secs(2);

/// How long the files that plugins already changed may take when the app leaves the screen.
const SAVE_PATIENCE: Duration = Duration::from_secs(3);

/// What plugins learn about the phone.
#[derive(Clone, Debug)]
pub struct Device {
    pub os: OperatingSystem,
    pub form_factor: FormFactor,
    /// A BCP 47 tag.
    pub language: String,
    /// An IANA name.
    pub time_zone: String,
    pub app_version: String,
    pub dark_mode: bool,
    pub viewport: Viewport,
}

/// Why a plugin that is turned on does not run.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The app asks the person, and calls [`PhonePlugins::turn_on`] when they agree.
    #[error("the person has not agreed to what the plugin asks for")]
    Unaccepted(Unaccepted),
    /// The rules of [`PhonePlugins::follow_rules`] keep it off.
    #[error("{0}")]
    Refused(String),
    #[error("the plugin is not installed")]
    NotInstalled,
    #[error(transparent)]
    Install(#[from] InstallError),
    #[error(transparent)]
    Spawn(#[from] SpawnError),
    #[error(transparent)]
    Plugin(#[from] PluginError),
}

/// Why a plugin may not run, for the person to read.
type Refusal = Box<dyn Fn(&Manifest) -> Option<String> + Send + Sync>;

pub struct PhonePlugins {
    shared: Arc<Shared>,
    running: Arc<Running>,
    device: Mutex<Device>,
    runs: AtomicU32,
    refuses: Mutex<Refusal>,
    /// Plugins start and end one after the other.
    turn: Mutex<()>,
}

impl PhonePlugins {
    /// Runs nothing yet. `index` has the notes of the vault.
    pub fn new(
        vault: Vault,
        index: Snapshot,
        app: Arc<dyn App>,
        device: Device,
    ) -> io::Result<Self> {
        let files = Arc::new(Files::new(vault.clone()));
        let notes = Notes::new(files.clone());
        notes.set_index(index);
        Ok(Self {
            shared: Arc::new(Shared {
                app,
                files,
                notes,
                storage: Storage::new(vault),
                web: Web::default(),
                queue: Queue::new()?,
            }),
            running: Arc::default(),
            device: Mutex::new(device),
            runs: AtomicU32::new(0),
            refuses: Mutex::new(Box::new(|_| None)),
            turn: Mutex::default(),
        })
    }

    fn vault(&self) -> &Vault {
        self.shared.files.vault()
    }

    /// The plugins of Pitaya in the vault. Those of Obsidian do not run on phones.
    pub fn installed(&self) -> Found {
        let mut found = Found::read(self.vault());
        let is_own = |plugin: &InstalledPlugin| plugin.kind == PluginKind::Pitaya;
        found.plugins.retain(is_own);
        found
    }

    /// Says which plugins may run, from the next start on.
    pub fn follow_rules(
        &self,
        refuses: impl Fn(&Manifest) -> Option<String> + Send + Sync + 'static,
    ) {
        *self.refuses.lock() = Box::new(refuses);
    }

    fn refusal(&self, manifest: &Manifest) -> Option<StartError> {
        (self.refuses.lock())(manifest).map(StartError::Refused)
    }

    /// Starts every plugin that is turned on and does not run, and answers with those that could not.
    /// What is gone from the vault, or may not run any more, ends.
    pub fn start(&self) -> Vec<(Manifest, StartError)> {
        let _turn = self.turn.lock();
        let found = self.installed();
        for id in self.running.ids() {
            let plugin = found.plugins.iter().find(|plugin| plugin.manifest.id == id);
            let stays = plugin.is_some_and(|plugin| {
                found.switches.is_on(id.as_str()) && self.refusal(&plugin.manifest).is_none()
            });
            if !stays {
                self.end(&id);
            }
        }
        let on = found.plugins.into_iter().filter(|plugin| {
            let id = &plugin.manifest.id;
            found.switches.is_on(id.as_str()) && self.running.plugin(id).is_none()
        });
        let loading: Vec<_> = on
            .map(|plugin| {
                let unaccepted = found.switches.unaccepted(&plugin);
                let refusal = (self.refusal(&plugin.manifest))
                    .or_else(|| unaccepted.map(StartError::Unaccepted));
                let spawned = refusal.map_or_else(|| self.spawn(&plugin), Err);
                let loading = spawned.map(|running| (running.load(), running));
                (plugin.manifest, loading)
            })
            .collect();
        let mut failed = Vec::new();
        for (manifest, loading) in loading {
            let started = loading.and_then(|(loaded, plugin)| {
                let loaded = loaded.wait_blocking();
                self.enable(&plugin, loaded)
            });
            if let Err(error) = started {
                failed.push((manifest, error));
            }
        }
        failed
    }

    /// Starts a plugin whose permissions the person has just accepted, and remembers that in the
    /// vault. A plugin that runs starts again.
    pub fn turn_on(&self, id: &PluginId, accepted: Permissions) -> Result<(), StartError> {
        let _turn = self.turn.lock();
        self.end(id);
        let mut found = self.installed();
        let mut plugins = found.plugins.into_iter();
        let plugin = plugins.find(|plugin| plugin.manifest.id == *id);
        let plugin = plugin.ok_or(StartError::NotInstalled)?;
        if let Some(refusal) = self.refusal(&plugin.manifest) {
            return Err(refusal);
        }
        let switch = Switch::on(id.clone(), accepted);
        switch.save(self.vault())?;
        found.switches.apply(&switch);
        if let Some(unaccepted) = found.switches.unaccepted(&plugin) {
            return Err(StartError::Unaccepted(unaccepted));
        }
        let plugin = self.spawn(&plugin)?;
        let loaded = plugin.load().wait_blocking();
        self.enable(&plugin, loaded)
    }

    pub fn turn_off(&self, id: &PluginId) -> Result<(), InstallError> {
        let _turn = self.turn.lock();
        self.end(id);
        Switch::off(id.clone()).save(self.vault())
    }

    /// Ends a plugin while its files change. It stays turned on, and [`PhonePlugins::start`] goes on
    /// with it.
    pub fn pause(&self, id: &PluginId) {
        let _turn = self.turn.lock();
        self.end(id);
    }

    /// Ends every plugin, before the vault closes. They stay turned on.
    pub fn stop(&self) {
        let _turn = self.turn.lock();
        for id in self.running.ids() {
            self.end(&id);
        }
        self.save();
    }

    /// Forgets what a plugin kept on this phone, when it is removed.
    pub fn forget(&self, id: &PluginId) -> Result<(), plugin_host::HostError> {
        let _turn = self.turn.lock();
        self.end(id);
        self.shared.storage.delete(id)
    }

    /// The app leaves the screen, and the system may end it at any time. Nothing waits for its time
    /// to be saved. `false` when a plugin still changes files.
    pub fn save(&self) -> bool {
        self.shared.storage.save_all();
        self.shared.queue.finish(SAVE_PATIENCE)
    }

    pub fn is_any_on(&self) -> bool {
        !self.running.ids().is_empty()
    }

    /// For its commands and settings. Holding it for long would keep a plugin that ended.
    pub fn plugin(&self, id: &PluginId) -> Option<Arc<Plugin>> {
        self.running.plugin(id)
    }

    /// Its `styles.css`, for the classes that it gives to texts of notes.
    pub fn styles(&self, id: &PluginId) -> Option<Arc<Stylesheet>> {
        self.running.styles(id)
    }

    /// Opens a view under an id that the app chooses. See [`Plugin::show_view`].
    pub fn show_view(&self, id: &PluginId, shown: &str, view: &str) -> Result<(), PluginError> {
        match self.running.show(id, shown) {
            Some(plugin) => plugin.show_view(shown, view, None).wait_blocking(),
            None => Ok(()),
        }
    }

    /// The view or the dialog left the screen. What it still sends does not reach the app.
    pub fn hide_view(&self, id: &PluginId, shown: &str) -> Result<(), PluginError> {
        match self.running.hide(id, shown) {
            Some(plugin) => plugin.hide_view(shown).wait_blocking(),
            None => Ok(()),
        }
    }

    /// The files of the vault changed, whoever did it. `index` already knows the changes.
    pub fn vault_changed(&self, changes: &[Change], files: &vault::Snapshot, index: Snapshot) {
        self.shared.notes.set_index(index);
        for change in changes {
            let path = match change {
                Change::Added(entry) | Change::Modified { entry, .. } | Change::Removed(entry) => {
                    entry.path()
                }
                Change::Renamed { to, .. } => to,
            };
            if let Some(change) = vault_change(change, files) {
                self.running.send(&HostEvent::VaultChanged(change));
            }
            if path.is_markdown()
                && let Some(path) = plugin_path(path)
            {
                self.running.send(&HostEvent::MetadataChanged { path });
            }
        }
    }

    pub fn bookmarks_changed(&self, bookmarks: &notes_index::Bookmarks) {
        let bookmarks = plugin_bookmarks(bookmarks);
        self.running
            .send(&HostEvent::BookmarksChanged { bookmarks });
    }

    pub fn active_file_changed(&self, path: Option<&vault::VaultPath>) {
        let path = path.and_then(plugin_path);
        self.running.send(&HostEvent::ActiveFileChanged { path });
    }

    pub fn theme_changed(&self, name: String, dark_mode: bool) {
        self.device.lock().dark_mode = dark_mode;
        self.running
            .send(&HostEvent::ThemeChanged { name, dark_mode });
    }

    pub fn viewport_changed(&self, viewport: Viewport) {
        self.device.lock().viewport = viewport;
        self.running.send(&HostEvent::ViewportChanged(viewport));
    }

    fn spawn(&self, plugin: &InstalledPlugin) -> Result<Arc<Plugin>, StartError> {
        let PluginPackage {
            kind,
            manifest,
            source,
            styles,
            folder,
        } = plugin.package(self.vault())?;
        let id = manifest.id.clone();
        self.shared.files.set_home(id, folder);
        let looks = (styles.as_deref()).map(|styles| read_styles(manifest.id.as_str(), styles));
        let run = self.runs.fetch_add(1, Ordering::Relaxed);
        let host = PhoneHost::new(self.shared.clone(), Arc::downgrade(&self.running), run);
        let spec = PluginSpec {
            kind,
            granted: plugin.permissions(),
            manifest,
            source,
            styles,
            limits: Limits::of_phone(),
            platform: self.platform(),
        };
        let plugin = Arc::new(Plugin::spawn(spec, Arc::new(host))?);
        self.running.add(run, plugin.clone(), looks);
        Ok(plugin)
    }

    fn enable(
        &self,
        plugin: &Arc<Plugin>,
        loaded: Result<(), PluginError>,
    ) -> Result<(), StartError> {
        let enabled = loaded.and_then(|()| plugin.enable().wait_blocking());
        if let Err(error) = enabled {
            self.running.remove(plugin.id());
            return Err(error.into());
        }
        let path: Option<VaultPath> = match self.shared.app.workspace() {
            Ok(workspace) => workspace.active_file,
            Err(error) => {
                log::warn!(
                    "plugin {} starts without the open note: {error}",
                    plugin.id()
                );
                None
            }
        };
        plugin.send(HostEvent::ActiveFileChanged { path });
        plugin.send(HostEvent::LayoutReady { is_opening: true });
        Ok(())
    }

    /// Gives the code of a plugin time to end. Its last changes of files are still done.
    fn end(&self, id: &PluginId) {
        let Some(plugin) = self.running.remove(id) else {
            return;
        };
        let disabled = plugin.disable();
        let (sender, ended) = mpsc::channel();
        thread::spawn(move || sender.send(disabled.wait_blocking()).ok());
        match ended.recv_timeout(FAREWELL) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => log::warn!("plugin {id} did not end properly: {error}"),
            Err(_) => log::warn!("plugin {id} did not end within {FAREWELL:?}"),
        }
    }

    fn platform(&self) -> Platform {
        let device = self.device.lock().clone();
        let location = self.vault().location();
        let name = location.file_name().unwrap_or_default();
        Platform {
            os: device.os,
            form_factor: device.form_factor,
            language: device.language,
            time_zone: device.time_zone,
            app_version: device.app_version,
            obsidian_version: String::new(),
            vault_name: name.to_string_lossy().into_owned(),
            vault_path: Some(location.to_owned()),
            dark_mode: device.dark_mode,
            viewport: device.viewport,
        }
    }
}
