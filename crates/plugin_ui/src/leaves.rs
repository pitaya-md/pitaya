//! The panes that plugins open in the window, and the commands that open them.

use std::sync::Arc;

use dom_view::PluginDocument;
use futures::{FutureExt, future::join_all};
use gpui::{App, AppContext, Context, Entity, Task, Window};
use language::tr;
use plugin_host::{HostEvent, Leaf, OpenTarget, PluginId, dom::NodeId};
use plugin_vault::plugin_path;
use rustc_hash::FxHashSet;
use serde_json::{Map, Value};
use workspace::{Edge, Location, Workspace};

use crate::{
    contributions::{List, sidebar, view_id},
    plugin_view::{Place, PluginView},
    plugins::{PluginState, Plugins},
};

/// Names a leaf of one start of a plugin. After the next start the plugin counts from one again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LeafId {
    run: u32,
    id: String,
}

pub(crate) struct OpenLeaf {
    pub(crate) leaf: Leaf,
    is_shown: bool,
}

/// A leaf for a view that has none.
pub(crate) struct TakenLeaf {
    pub(crate) leaf: LeafId,
    pub(crate) title: String,
    pub(crate) document: Entity<PluginDocument>,
    pub(crate) node: NodeId,
}

fn location(plugin: &PluginId, leaf: &Leaf) -> Location {
    let path = leaf.file.as_ref();
    let path = path.and_then(|path| vault::VaultPath::parse(path.as_str()).ok());
    Location::new(view_id(plugin, &leaf.view_type), path, Value::Null)
}

/// The edge of the active pane where a new one goes.
pub(crate) fn edge(target: OpenTarget) -> Option<Edge> {
    match target {
        OpenTarget::Active => None,
        OpenTarget::Left => Some(Edge::Left),
        OpenTarget::Right => Some(Edge::Right),
        OpenTarget::Top => Some(Edge::Top),
        OpenTarget::Bottom => Some(Edge::Bottom),
    }
}

impl Plugins {
    pub(crate) fn leaf_opened(
        &mut self,
        plugin: &PluginId,
        run: u32,
        leaf: Leaf,
        cx: &mut Context<Self>,
    ) {
        let Some(running) = self.run_mut(plugin, run) else {
            return;
        };
        cx.notify();
        let mut known = running.leaves.iter_mut();
        if let Some(known) = known.find(|known| known.leaf.id == leaf.id) {
            let has_moved = location(plugin, &known.leaf) != location(plugin, &leaf);
            if !has_moved {
                known.leaf = leaf;
                return;
            }
            let old = location(plugin, &known.leaf);
            running.leaves.retain(|known| known.leaf.id != leaf.id);
            self.in_window(cx, move |workspace, window, cx| {
                workspace.close_item(&old, window, cx);
            });
        }

        let Some(running) = self.run_mut(plugin, run) else {
            return;
        };
        let place = location(plugin, &leaf);
        // A pane has one tab for each view type and file, so the new leaf takes the place of an old
        // one.
        let is_replaced =
            |old: &OpenLeaf| old.leaf.side == leaf.side && location(plugin, &old.leaf) == place;
        for old in running.leaves.extract_if(.., |old| is_replaced(old)) {
            if let Some(plugin) = &running.plugin {
                plugin.send(HostEvent::LeafClosed { id: old.leaf.id });
            }
        }
        if let Some(side) = sidebar(leaf.side) {
            running.contributions.add_panel(plugin, &leaf, side, cx);
        }
        let is_awaited = running
            .awaited
            .iter()
            .position(|view| *view == leaf.view_type);
        let is_tab = sidebar(leaf.side).is_none();
        let edge = edge(leaf.target);
        let replaces_file = leaf.replaces_file;
        running.leaves.push(OpenLeaf {
            leaf,
            is_shown: false,
        });
        match is_awaited {
            Some(index) if is_tab => {
                running.awaited.remove(index);
            }
            _ if is_tab => self.in_window(cx, move |workspace, window, cx| match edge {
                Some(edge) => workspace.open_at_edge(place, edge, window, cx),
                None if replaces_file => workspace.open_instead(place, window, cx),
                None => workspace.open(place, window, cx),
            }),
            _ => {}
        }
    }

    pub(crate) fn leaf_revealed(
        &mut self,
        plugin: &PluginId,
        run: u32,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(running) = self.run_mut(plugin, run) else {
            return;
        };
        let mut leaves = running.leaves.iter();
        let Some(open) = leaves.find(|open| open.leaf.id == id) else {
            return;
        };
        let place = location(plugin, &open.leaf);
        let is_tab = sidebar(open.leaf.side).is_none();
        self.in_window(cx, move |workspace, window, cx| {
            if is_tab {
                if !workspace.show_tab_of(&place, window, cx) {
                    workspace.open(place, window, cx);
                }
            } else {
                workspace.show_panel(&place.kind, window, cx);
            }
        });
    }

    /// The plugin closed a leaf.
    pub(crate) fn leaf_closed(
        &mut self,
        plugin: &PluginId,
        run: u32,
        id: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(running) = self.run_mut(plugin, run) else {
            return;
        };
        let index = running.leaves.iter().position(|open| open.leaf.id == id);
        let Some(closed) = index.map(|index| running.leaves.remove(index)) else {
            return;
        };
        cx.notify();
        let place = location(plugin, &closed.leaf);
        if sidebar(closed.leaf.side).is_none() {
            self.in_window(cx, move |workspace, window, cx| {
                workspace.close_item(&place, window, cx);
            });
        } else {
            running.contributions.remove(List::Panels, &place.kind, cx);
        }
    }

    /// The user closed the pane of a leaf.
    pub(crate) fn close_leaf(&mut self, plugin: &PluginId, leaf: &LeafId) {
        let Some(running) = self.run_mut(plugin, leaf.run) else {
            return;
        };
        let count = running.leaves.len();
        running.leaves.retain(|open| open.leaf.id != leaf.id);
        if running.leaves.len() < count
            && let Some(plugin) = &running.plugin
        {
            let id = leaf.id.clone();
            plugin.send(HostEvent::LeafClosed { id });
        }
    }

    /// A pane shows a leaf for the first time.
    pub(crate) fn leaf_shown(&self, plugin: &PluginId, leaf: &LeafId) {
        let running = self.running(plugin).filter(|it| it.run == leaf.run);
        if let Some(plugin) = running.and_then(|running| running.plugin.as_ref()) {
            let id = leaf.id.clone();
            plugin.send(HostEvent::LeafShown { id });
        }
    }

    pub(crate) fn leaf_title(&self, plugin: &PluginId, leaf: &LeafId) -> Option<&str> {
        let running = self.running(plugin).filter(|it| it.run == leaf.run)?;
        let mut leaves = running.leaves.iter();
        let open = leaves.find(|open| open.leaf.id == leaf.id)?;
        Some(&open.leaf.title)
    }

    /// Gives a view a leaf that nobody shows.
    pub(crate) fn take_leaf(
        &mut self,
        plugin: &PluginId,
        view_type: &str,
        place: &Place,
    ) -> Option<TakenLeaf> {
        let running = self.running_mut(plugin)?;
        let mut leaves = running.leaves.iter_mut();
        let open = leaves.find(|open| {
            let is_in_place = match place {
                Place::Panel => sidebar(open.leaf.side).is_some(),
                Place::Tab(path) => {
                    sidebar(open.leaf.side).is_none() && location(plugin, &open.leaf).path == *path
                }
            };
            !open.is_shown && is_in_place && open.leaf.view_type == view_type
        })?;
        open.is_shown = true;
        Some(TakenLeaf {
            leaf: LeafId {
                run: running.run,
                id: open.leaf.id.clone(),
            },
            title: open.leaf.title.clone(),
            document: running.document.clone(),
            node: open.leaf.node,
        })
    }

    /// Asks a plugin for a view that a tab from the last session shows. `false` when it cannot be
    /// asked yet.
    pub(crate) fn ask_for_view(
        &mut self,
        id: &PluginId,
        view_type: &str,
        path: Option<&vault::VaultPath>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(running) = self.running_mut(id) else {
            return false;
        };
        let (PluginState::Running, Some(plugin)) = (&running.state, &running.plugin) else {
            return false;
        };
        let file = path.and_then(plugin_path);
        let state = file.map(|path| ("file".to_owned(), Value::from(path.as_str())));
        let call = plugin.open_view(view_type, &state.into_iter().collect::<Map<_, _>>());
        running.awaited.push(view_type.to_owned());
        let (id, run, view_type) = (id.clone(), running.run, view_type.to_owned());
        cx.spawn(async move |this, cx| {
            let Err(error) = call.wait().await else {
                return;
            };
            log::warn!("plugin {id} did not open {view_type}: {error}");
            this.update(cx, |this, _| {
                if let Some(running) = this.run_mut(&id, run) {
                    running.awaited.retain(|awaited| *awaited != view_type);
                }
            })
            .ok();
        })
        .detach();
        true
    }

    /// How the user knows a plugin.
    pub(crate) fn name<'a>(&'a self, id: &'a PluginId) -> &'a str {
        let mut installed = self.installed().iter();
        let installed = installed.find(|plugin| plugin.manifest.id == *id);
        installed.map_or(id.as_str(), |plugin| &plugin.manifest.name)
    }

    /// What a pane says while it has no view to show.
    pub(crate) fn why_no_view(&self, id: &PluginId) -> String {
        let name = self.name(id);
        match self.state(id) {
            Some(PluginState::Starting) => tr!("{name} is starting…"),
            Some(PluginState::Running) => String::new(),
            Some(PluginState::Failed(_)) => tr!("{name} stopped."),
            None => tr!("{name} is not turned on in this vault."),
        }
    }

    pub(crate) fn run_command(
        &mut self,
        id: &PluginId,
        command: &str,
        payload: Option<&Value>,
        cx: &mut Context<Self>,
    ) {
        let running = self.running(id);
        let Some(plugin) = running.and_then(|running| running.plugin.as_ref()) else {
            let text = self.why_no_view(id);
            let toast = ui::Toast::new(ui::ToastKind::Info, text);
            return self.show_toast(toast, cx);
        };
        let call = match payload {
            Some(payload) => plugin.run_command_on(command, payload),
            None => plugin.run_command(command),
        };
        let (id, command) = (id.clone(), command.to_owned());
        cx.spawn(async move |this, cx| {
            let Err(error) = call.wait().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.command_failed(&id, &command, &error.to_string(), cx);
            })
            .ok();
        })
        .detach();
    }

    /// The ids of the commands that the plugins say do nothing right now.
    pub(crate) fn unavailable_commands(&self, cx: &App) -> Task<FxHashSet<Arc<str>>> {
        let running = self.all_running();
        let calls = running.filter_map(|(id, running)| {
            let answer = running.plugin.as_ref()?.unavailable_commands().wait();
            let id = id.clone();
            Some(answer.map(move |answer| {
                answer.unwrap_or_else(|error| {
                    log::warn!("plugin {id} does not say which commands apply: {error}");
                    Vec::new()
                })
            }))
        });
        let calls = join_all(calls);
        cx.background_spawn(async move {
            let ids = calls.await.into_iter().flatten();
            ids.map(Arc::from).collect()
        })
    }

    /// Whether a leaf is of the start of the plugin that runs now.
    pub(crate) fn is_current(&self, plugin: &PluginId, leaf: &LeafId) -> bool {
        self.running(plugin).is_some_and(|it| it.run == leaf.run)
    }

    fn focus_leaf(&mut self, focused: Option<(PluginId, LeafId)>) {
        if self.focused_leaf == focused {
            return;
        }
        let event = match &focused {
            Some((plugin, leaf)) => Some((
                plugin,
                HostEvent::LeafFocused {
                    id: leaf.id.clone(),
                },
            )),
            None => self.focused_leaf.as_ref().map(|(plugin, _)| {
                let path = self.active_file.clone();
                (plugin, HostEvent::ActiveFileChanged { path })
            }),
        };
        if let Some((plugin, event)) = event
            && let Some(plugin) = self.running(plugin).and_then(|it| it.plugin.as_ref())
        {
            plugin.send(event);
        }
        self.focused_leaf = focused;
    }

    /// Tells the plugins which file the user looks at. A view of a plugin is no file, and leaves the
    /// last one active, but its own plugin hears of it.
    pub(crate) fn follow_active_file(&mut self, workspace: &Entity<Workspace>, cx: &App) {
        let pane = workspace.read(cx).pane().read(cx);
        let item = pane.active_item();
        if let Some(view) = item.and_then(|item| item.downcast::<PluginView>()) {
            if let Some(leaf) = view.read(cx).leaf() {
                self.focus_leaf(Some(leaf));
            }
            return;
        }
        let path = pane.active_path().and_then(plugin_path);
        if self.active_file != path {
            self.active_file.clone_from(&path);
            self.focused_leaf = None;
            self.broadcast(&HostEvent::ActiveFileChanged { path });
        }
        self.focus_leaf(None);
    }

    /// Does something with the window of the vault, as soon as nobody works on the plugins.
    pub(crate) fn in_window(
        &self,
        cx: &mut Context<Self>,
        action: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let Some((workspace, window)) = self.workspace.clone() else {
            return;
        };
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    workspace.update(cx, |workspace, cx| action(workspace, window, cx))
                })
                .flatten()
                .unwrap_or_else(|error| log::debug!("the window is gone: {error}"));
        });
    }
}
