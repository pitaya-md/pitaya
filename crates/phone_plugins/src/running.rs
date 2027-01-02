use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use css::Stylesheet;
use parking_lot::Mutex;
use plugin_host::{HostEvent, Plugin, PluginEvent, PluginId};

/// The plugins that run now.
#[derive(Default)]
pub(crate) struct Running(Mutex<HashMap<PluginId, RunningPlugin>>);

struct RunningPlugin {
    run: u32,
    plugin: Arc<Plugin>,
    styles: Option<Arc<Stylesheet>>,
    /// The ids of its views and dialogs that are on the screen.
    shown: HashSet<String>,
}

impl Running {
    pub(crate) fn add(&self, run: u32, plugin: Arc<Plugin>, styles: Option<Arc<Stylesheet>>) {
        let running = RunningPlugin {
            run,
            plugin: plugin.clone(),
            styles,
            shown: HashSet::new(),
        };
        self.0.lock().insert(plugin.id().clone(), running);
    }

    pub(crate) fn remove(&self, id: &PluginId) -> Option<Arc<Plugin>> {
        let removed = self.0.lock().remove(id);
        removed.map(|running| running.plugin)
    }

    pub(crate) fn plugin(&self, id: &PluginId) -> Option<Arc<Plugin>> {
        let running = self.0.lock();
        running.get(id).map(|running| running.plugin.clone())
    }

    pub(crate) fn styles(&self, id: &PluginId) -> Option<Arc<Stylesheet>> {
        self.0.lock().get(id)?.styles.clone()
    }

    pub(crate) fn ids(&self) -> Vec<PluginId> {
        self.0.lock().keys().cloned().collect()
    }

    /// Plugins that may not hear of an event do not get it.
    pub(crate) fn send(&self, event: &HostEvent) {
        for running in self.0.lock().values() {
            running.plugin.send(event.clone());
        }
    }

    pub(crate) fn show(&self, id: &PluginId, view: &str) -> Option<Arc<Plugin>> {
        let mut running = self.0.lock();
        let running = running.get_mut(id)?;
        running.shown.insert(view.to_owned());
        Some(running.plugin.clone())
    }

    pub(crate) fn hide(&self, id: &PluginId, view: &str) -> Option<Arc<Plugin>> {
        let mut running = self.0.lock();
        let running = running.get_mut(id)?;
        running.shown.remove(view);
        Some(running.plugin.clone())
    }

    /// Whether the app should hear of an event. What an earlier run of a plugin still says, or a view
    /// that is no longer on the screen, would change what belongs to others.
    pub(crate) fn takes(&self, id: &PluginId, run: u32, event: &PluginEvent) -> bool {
        let mut plugins = self.0.lock();
        let Some(running) = plugins.get_mut(id).filter(|running| running.run == run) else {
            return false;
        };
        match event {
            PluginEvent::ModalOpened { id, .. } => {
                running.shown.insert(id.clone());
                true
            }
            PluginEvent::ViewChanged { id, .. } => running.shown.contains(id),
            PluginEvent::ViewClosed { id } => running.shown.remove(id),
            PluginEvent::Stopped(_) => {
                let stopped = plugins.remove(id);
                drop(plugins);
                drop(stopped);
                true
            }
            _ => true,
        }
    }
}
