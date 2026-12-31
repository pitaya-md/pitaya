//! What a plugin adds to the lists of the app, and takes back when it stops.
//!
//! The lists belong to the whole app, but plugins run once for each open vault. So an entry is
//! there as long as one vault needs it, and finds the plugin of its window when it is used.

use gpui::{App, AppContext, BorrowAppContext, Global};
use plugin_host::{Hotkey, LeafSide, PluginId, StatusSide, dom::NodeId};
use rustc_hash::FxHashMap;
use settings_ui::SettingsPages;
use ui::IconName;
use workspace::{
    Command, Commands, IdTaken, ItemKind, ItemKinds, PanelKind, PanelKinds, Side, StatusItemKind,
    StatusItemKinds, StatusPlace,
};

use crate::{
    plugin_settings, plugin_status::PluginStatus, plugin_view::PluginView, plugins::Plugins,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum List {
    Commands,
    Tabs,
    Panels,
    Settings,
    StatusItems,
}

/// How many vaults need an entry.
#[derive(Default)]
struct Needed(FxHashMap<(List, String), usize>);

impl Global for Needed {}

/// The entries of one running plugin.
#[derive(Default)]
pub(crate) struct Contributions(Vec<(List, String)>);

/// The id of the tabs and panels that show views of one type.
pub(crate) fn view_id(plugin: &PluginId, view_type: &str) -> String {
    format!("plugin.{plugin}.{view_type}")
}

impl Contributions {
    pub(crate) fn has(&self, list: List, id: &str) -> bool {
        let mut own = self.0.iter();
        own.any(|(own_list, own_id)| *own_list == list && own_id == id)
    }

    /// Adds an entry unless another vault did. `add` puts it into the list.
    fn need(
        &mut self,
        list: List,
        id: String,
        add: impl FnOnce(&mut App) -> Result<(), IdTaken>,
        cx: &mut App,
    ) {
        if self.has(list, &id) {
            return;
        }
        let entry = (list, id);
        let is_new = !cx.default_global::<Needed>().0.contains_key(&entry);
        if is_new && let Err(error) = add(cx) {
            log::warn!("a plugin cannot add {:?}: {error}", entry.1);
            return;
        }
        cx.update_global(|needed: &mut Needed, _| {
            *needed.0.entry(entry.clone()).or_default() += 1;
        });
        self.0.push(entry);
    }

    pub(crate) fn remove(&mut self, list: List, id: &str, cx: &mut App) {
        let own = self.0.iter();
        let mut own = own.enumerate();
        let found = own.find(|(_, (own_list, own_id))| *own_list == list && own_id == id);
        if let Some((index, _)) = found {
            let entry = self.0.remove(index);
            release(entry, cx);
        }
    }

    pub(crate) fn remove_all(&mut self, cx: &mut App) {
        for entry in self.0.drain(..) {
            release(entry, cx);
        }
    }

    pub(crate) fn add_command(
        &mut self,
        plugin: &PluginId,
        plugin_name: &str,
        command: &plugin_host::Command,
        cx: &mut App,
    ) {
        let (plugin, id) = (plugin.clone(), command.id.clone());
        let mut entry = Command::in_workspace(id.clone(), command.name.clone(), {
            let id = id.clone();
            move |workspace, _, cx| {
                let plugins = Plugins::of(workspace.vault(), cx);
                plugins.update(cx, |plugins, cx| {
                    plugins.run_command(&plugin, &id, None, cx)
                });
            }
        });
        for keys in command.hotkeys.iter().filter_map(shortcut) {
            entry = entry.keys(keys);
        }
        let group = plugin_name.to_owned();
        let add = |cx: &mut App| Commands::register(group, [entry], cx);
        self.need(List::Commands, id, add, cx);
    }

    /// Adds what a click on an icon of the ribbon does, as a command. Pitaya has no ribbon.
    pub(crate) fn add_ribbon(
        &mut self,
        plugin: &PluginId,
        plugin_name: &str,
        title: &str,
        node: NodeId,
        cx: &mut App,
    ) {
        let id = format!("plugin.{plugin}.ribbon.{title}");
        let plugin = plugin.clone();
        let label = format!("{plugin_name}: {title}");
        let entry = Command::in_workspace(id.clone(), label, move |workspace, _, cx| {
            let plugins = Plugins::of(workspace.vault(), cx);
            plugins.read(cx).click(&plugin, node);
        });
        let group = plugin_name.to_owned();
        let add = |cx: &mut App| Commands::register(group, [entry], cx);
        self.need(List::Commands, id, add, cx);
    }

    /// Adds a place in the status bar for everything that the plugin shows on this side.
    pub(crate) fn add_status_items(&mut self, plugin: &PluginId, side: StatusSide, cx: &mut App) {
        let (id, place) = match side {
            StatusSide::Left => (format!("plugin.{plugin}.left"), StatusPlace::Start),
            StatusSide::Right => (format!("plugin.{plugin}"), StatusPlace::End),
        };
        let plugin = plugin.clone();
        let kind = StatusItemKind::new(id.clone(), place, move |request, window, cx| {
            cx.new(|cx| PluginStatus::new(plugin.clone(), side, &request.vault, window, cx))
        });
        self.need(
            List::StatusItems,
            id,
            |cx| StatusItemKinds::add(kind, cx),
            cx,
        );
    }

    /// Adds the page of the plugin to the settings window.
    pub(crate) fn add_settings(&mut self, plugin: &PluginId, name: &str, cx: &mut App) {
        let page = plugin_settings::page(plugin, name);
        let add = |cx: &mut App| {
            SettingsPages::register([page], cx);
            Ok(())
        };
        self.need(List::Settings, plugin_settings::page_id(plugin), add, cx);
    }

    /// Lets tabs show views of this type.
    pub(crate) fn add_tabs(&mut self, plugin: &PluginId, view_type: &str, cx: &mut App) {
        let id = view_id(plugin, view_type);
        let (plugin, view_type) = (plugin.clone(), view_type.to_owned());
        let kind = ItemKind::new(id.clone(), view_type.clone(), move |request, window, cx| {
            PluginView::open_tab(&plugin, &view_type, request, window, cx)
        });
        let kind = kind.icon(IconName::Puzzle);
        self.need(List::Tabs, id, |cx| ItemKinds::add(kind, cx), cx);
    }

    /// Adds a panel to a sidebar for views of this type.
    pub(crate) fn add_panel(
        &mut self,
        plugin: &PluginId,
        leaf: &plugin_host::Leaf,
        side: Side,
        cx: &mut App,
    ) {
        let id = view_id(plugin, &leaf.view_type);
        let (plugin, view_type) = (plugin.clone(), leaf.view_type.clone());
        let icon = IconName::from_lucide(&leaf.icon).unwrap_or(IconName::Puzzle);
        let title = leaf.title.clone();
        let kind = PanelKind::new(id.clone(), title, icon, side, move |request, window, cx| {
            PluginView::open_panel(&plugin, &view_type, request, window, cx)
        });
        self.need(List::Panels, id, |cx| PanelKinds::add(kind, cx), cx);
    }
}

fn release(entry: (List, String), cx: &mut App) {
    let is_last = cx.update_default_global(|needed: &mut Needed, _| {
        let count = needed.0.entry(entry.clone()).or_default();
        *count = count.saturating_sub(1);
        let is_last = *count == 0;
        if is_last {
            needed.0.remove(&entry);
        }
        is_last
    });
    if !is_last {
        return;
    }
    let (list, id) = entry;
    match list {
        List::Commands => Commands::unregister(&[id], cx),
        List::Tabs => ItemKinds::remove(&id, cx),
        List::Panels => PanelKinds::remove(&id, cx),
        List::Settings => SettingsPages::unregister(&[id], cx),
        List::StatusItems => StatusItemKinds::remove(&id, cx),
    }
}

/// The sidebar for a leaf, or `None` for one in the middle of the window.
pub(crate) fn sidebar(side: LeafSide) -> Option<Side> {
    match side {
        LeafSide::Main => None,
        LeafSide::Left => Some(Side::Left),
        LeafSide::Right => Some(Side::Right),
    }
}

/// `None` for a key that the app cannot name.
fn shortcut(hotkey: &Hotkey) -> Option<String> {
    let modifiers = hotkey.modifiers.iter().map(|modifier| {
        Some(match modifier.as_str() {
            "Mod" => "secondary-",
            "Ctrl" => "ctrl-",
            "Meta" => "super-",
            "Shift" => "shift-",
            "Alt" => "alt-",
            _ => return None,
        })
    });
    let modifiers: String = modifiers.collect::<Option<_>>()?;
    let key = hotkey.key.to_lowercase();
    let key = match key.strip_prefix("arrow").unwrap_or(&key) {
        " " => "space",
        "" => return None,
        key => key,
    };
    Some(format!("{modifiers}{key}"))
}
