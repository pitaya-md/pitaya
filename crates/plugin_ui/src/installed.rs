//! The plugins that lie in the folder of a vault, and which of them are turned on.

use std::{collections::HashSet, mem, rc::Rc};

use futures::{FutureExt, future::Shared};
use gpui::{App, AppContext, Context, Global, Task};
use language::tr;
use plugin_host::{Permissions, PluginId, PluginKind};
use plugin_vault::{BrokenPlugin, Found, InstalledPlugin, Switch, Switches, Unaccepted};
use settings_ui::DeviceConfig;
use ui::{Toast, ToastKind};
use vault::Vault;

use crate::plugins::Plugins;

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
    switches: Switches,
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
            switches: Switches::default(),
            looking: Task::ready(()),
            has_looked: false,
            opening: HashSet::new(),
            changing: Vec::new(),
            told_blocked: HashSet::new(),
            saving: Task::ready(()).shared(),
        }
    }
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
        self.installed.switches.is_on(id.as_str())
    }

    /// What the user has not agreed to yet, for a plugin that is on.
    pub(crate) fn unaccepted(&self, plugin: &InstalledPlugin) -> Option<Unaccepted> {
        self.installed.switches.unaccepted(plugin)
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
                this.installed.switches = found.switches;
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
                    let text = tr!(
                        "Waiting for your permission in Settings, Plugins: {waiting}",
                        waiting = waiting.join(", ")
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
            broken, switches, ..
        } = &self.installed;
        let new = broken.iter().filter(|broken| !known.contains(broken));
        for broken in new {
            let name = broken.folder.name();
            if are_allowed(cx) && switches.is_on(name) {
                let title = tr!("{name} does not run");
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
        let title = tr!(
            "{name} was blocked and does not run",
            name = plugin.manifest.name
        );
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
                        let text = tr!("{name} did not start: {error}");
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
        self.switch(Switch::on(id.clone(), accepted), cx);
    }

    /// Turns a plugin off and remembers it.
    pub fn turn_off(&mut self, id: &PluginId, cx: &mut Context<Self>) {
        self.switch(Switch::off(id.clone()), cx);
    }

    fn switch(&mut self, switch: Switch, cx: &mut Context<Self>) {
        self.installed.switches.apply(&switch);
        self.follow_switches(cx);
        cx.notify();

        let vault = self.vault_files().clone();
        let before = self.installed.saving.clone();
        let saving = cx.spawn(async move |this, cx| {
            before.await;
            let saved = cx.background_spawn(async move { switch.save(&vault) });
            if let Err(error) = saved.await {
                this.update(cx, |this, cx| {
                    let text = tr!("The vault did not keep which plugins are on: {error}");
                    this.show_toast(Toast::new(ToastKind::Error, text), cx);
                })
                .ok();
            }
        });
        let saving = saving.shared();
        self.installed.saving = saving.clone();
        cx.background_spawn(saving).detach();
    }
}
