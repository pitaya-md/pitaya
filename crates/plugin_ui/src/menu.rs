//! Menus that plugins show, and what they add to the menu of a file. The system draws them where it
//! can.

use std::{rc::Rc, time::Duration};

use futures::{FutureExt, future::join_all, pin_mut, select_biased};
use gpui::{App, AppContext, Context, DismissEvent, Entity, Task, WeakEntity, point, px};
use markdown_ui::MenuSource;
use plugin_host::{Menu, MenuEntry, MenuKind, PluginId, VaultPath};
use plugin_vault::plugin_path;
use serde::Deserialize;
use serde_json::{Value, json};
use ui::{AddItems, IconName, MenuItem};
use workspace::{Document, FileMenuExtension, ShownNote, TabMenuExtension};

use crate::{contributions::view_id, plugins::Plugins};

/// How long a context menu waits for the plugins.
const PATIENCE: Duration = Duration::from_millis(50);

/// An item that a Pitaya plugin declares. It runs a command of the plugin.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct DeclaredItem {
    label: String,
    icon: Option<String>,
    location: String,
    command: String,
}

impl DeclaredItem {
    /// Leaves out what is no item.
    pub(crate) fn all(declared: &Value) -> Vec<Self> {
        let declared = declared.as_array().into_iter().flatten();
        let read = declared.filter_map(|item| {
            Self::deserialize(item)
                .inspect_err(|error| log::warn!("an item of a menu is left out: {error}"))
                .ok()
        });
        read.collect()
    }

    pub(crate) fn is_in(&self, location: &str) -> bool {
        self.location == location
    }
}

/// The name of a menu for Pitaya plugins.
const fn location(menu: MenuKind) -> &'static str {
    match menu {
        MenuKind::File => "file",
        MenuKind::Editor => "editor",
    }
}

type Close = dyn Fn(Option<usize>, &mut App);

fn add_entries(list: ui::Menu, entries: Vec<MenuEntry>, close: &Rc<Close>) -> ui::Menu {
    entries.into_iter().fold(list, |list, entry| match entry {
        MenuEntry::Separator => list.separator(),
        MenuEntry::Heading { title } => list.heading(title),
        MenuEntry::Item(entry) => {
            let (close, index) = (close.clone(), entry.index);
            let mut item = MenuItem::new(entry.title, move |_, cx| close(Some(index), cx))
                .disabled(entry.disabled);
            if entry.checked {
                item = item.checked(true);
            }
            if let Some(icon) = icon_named(entry.icon.as_deref()) {
                item = item.icon(icon);
            }
            if entry.warning {
                item = item.destructive();
            }
            list.item(item)
        }
    })
}

fn icon_named(name: Option<&str>) -> Option<IconName> {
    IconName::from_lucide(name?)
}

fn add_declared(
    list: ui::Menu,
    declared: Vec<(PluginId, DeclaredItem)>,
    payload: impl Fn(&PluginId) -> Value,
    plugins: &WeakEntity<Plugins>,
) -> ui::Menu {
    declared.into_iter().fold(list, |list, (id, declared)| {
        let (plugins, payload) = (plugins.clone(), payload(&id));
        let command = declared.command;
        let item = MenuItem::new(declared.label, move |_, cx| {
            let ran = plugins.update(cx, |plugins, cx| {
                plugins.run_command(&id, &command, Some(&payload), cx);
            });
            ran.unwrap_or_else(|error| log::debug!("the vault is closed: {error}"));
        });
        list.item(match icon_named(declared.icon.as_deref()) {
            Some(icon) => item.icon(icon),
            None => item,
        })
    })
}

/// Asks the plugins what they add to a context menu. One that is too slow is left out.
fn ask(
    kind: MenuKind,
    path: &VaultPath,
    plugins: Entity<Plugins>,
    cx: &mut App,
) -> Option<Task<Option<AddItems>>> {
    let asked = plugins.read(cx).adding_to(kind);
    let declared = plugins.read(cx).declared_items(location(kind));
    if asked.is_empty() && declared.is_empty() {
        return None;
    }
    let payload = json!({ "location": location(kind), "filePath": path });
    let asked = asked.into_iter().map(|(id, plugin)| {
        let menu = match kind {
            MenuKind::File => plugin.file_menu(path),
            MenuKind::Editor => plugin.editor_menu(path),
        };
        let patience = cx.background_executor().timer(PATIENCE).fuse();
        async move {
            let menu = menu.wait().fuse();
            pin_mut!(menu, patience);
            let menu = select_biased! {
                menu = menu => menu,
                () = patience => {
                    log::warn!("{id} was too busy to add to a menu");
                    Ok(None)
                }
            };
            match menu {
                Ok(menu) => Some((id, menu?)),
                Err(error) => {
                    log::warn!("{id} could not add to a menu: {error}");
                    None
                }
            }
        }
    });
    let asked = join_all(asked.collect::<Vec<_>>());
    let plugins = plugins.downgrade();
    Some(cx.foreground_executor().spawn(async move {
        let menus: Vec<_> = asked.await.into_iter().flatten().collect();
        let is_empty = menus.is_empty() && declared.is_empty();
        (!is_empty).then(|| {
            Box::new(move |list| {
                let list = add_declared(list, declared, |_| payload.clone(), &plugins);
                add_menus(list, menus, &plugins)
            }) as _
        })
    }))
}

fn add_menus(
    list: ui::Menu,
    menus: Vec<(PluginId, Menu)>,
    plugins: &WeakEntity<Plugins>,
) -> ui::Menu {
    menus.into_iter().fold(list, |list, (plugin, menu)| {
        let (plugins, id) = (plugins.clone(), menu.id);
        let close = move |chosen, cx: &mut App| {
            let closed = plugins.update(cx, |plugins, cx| {
                plugins.menu_closed(&plugin, id, chosen, cx);
            });
            closed.unwrap_or_else(|error| log::debug!("the vault is closed: {error}"));
        };
        add_entries(list, menu.entries, &(Rc::new(close) as Rc<Close>))
    })
}

/// Puts the items of plugins into the context menu of files.
pub(crate) fn file_menu() -> FileMenuExtension {
    FileMenuExtension::new("plugins", |path, vault, cx| {
        ask(
            MenuKind::File,
            &plugin_path(path)?,
            Plugins::of(vault, cx),
            cx,
        )
    })
}

/// Puts the items that plugins declare into the context menu of tabs.
pub(crate) fn tab_menu() -> TabMenuExtension {
    TabMenuExtension::new("plugins", |tab, location, vault, cx| {
        let plugins = Plugins::of(vault, cx);
        let declared = plugins.read(cx).declared_items("tab");
        if declared.is_empty() {
            return None;
        }
        let (tab, location) = (tab.as_str().to_owned(), location.clone());
        let plugins = plugins.downgrade();
        Some(Box::new(move |list| {
            let payload = |plugin: &PluginId| match &location.path {
                Some(path) => {
                    json!({ "location": "tab", "tabId": tab, "filePath": path.as_str() })
                }
                None => {
                    let own = location.kind.strip_prefix(&view_id(plugin, ""));
                    let view = own.unwrap_or(&location.kind);
                    json!({ "location": "tab", "tabId": tab, "viewId": view })
                }
            };
            add_declared(list, declared, payload, &plugins)
        }))
    })
}

/// Puts the items of plugins into the context menu of a note's text.
pub(crate) struct EditorMenu {
    document: Entity<Document>,
    plugins: Entity<Plugins>,
}

impl EditorMenu {
    pub(crate) fn new(note: &ShownNote, plugins: Entity<Plugins>) -> Self {
        Self {
            document: note.document.clone(),
            plugins,
        }
    }
}

impl MenuSource for EditorMenu {
    fn items(&self, cx: &mut App) -> Option<Task<Option<AddItems>>> {
        let path = plugin_path(self.document.read(cx).path())?;
        ask(MenuKind::Editor, &path, self.plugins.clone(), cx)
    }
}

impl Plugins {
    pub(crate) fn show_menu(&self, plugin: &PluginId, menu: Menu, cx: &mut Context<Self>) {
        let (this, plugin) = (cx.weak_entity(), plugin.clone());
        self.in_window(cx, move |workspace, window, cx| {
            let id = menu.id;
            let close = move |chosen: Option<usize>, cx: &mut App| {
                this.update(cx, |plugins, cx| {
                    plugins.menu_closed(&plugin, id, chosen, cx);
                })
                .unwrap_or_else(|error| log::debug!("the vault is closed: {error}"));
            };
            let floating = workspace.floating_menu().clone();
            let closed = window.subscribe(&floating, cx, {
                let close = close.clone();
                move |_, _: &DismissEvent, _, cx| close(None, cx)
            });
            let plugins = Self::of(workspace.vault(), cx);
            plugins.update(cx, |plugins, _| plugins.open_menu = Some(closed));
            let build =
                |list, _: &mut App| add_entries(list, menu.entries, &(Rc::new(close) as Rc<Close>));
            let place = point(px(menu.x as f32), px(menu.y as f32));
            floating.update(cx, |floating, cx| floating.show(build, place, window, cx));
        });
    }

    fn menu_closed(&self, id: &PluginId, menu: u32, chosen: Option<usize>, cx: &App) {
        let Some(plugin) = self.running(id).and_then(|it| it.plugin.as_ref()) else {
            return;
        };
        let (id, closed) = (id.clone(), plugin.close_menu(menu, chosen));
        cx.background_spawn(async move {
            if let Err(error) = closed.wait().await {
                log::warn!("a menu of {id} failed: {error}");
            }
        })
        .detach();
    }
}
