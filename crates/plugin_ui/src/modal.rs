//! The dialogs that plugins put over the window.

use dom_view::{DomView, Sizing};
use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled,
    Subscription, WeakEntity, Window, accesskit::Role, div,
};
use plugin_host::{
    DomEvent, HostEvent, PluginId,
    dom::{Document, NodeId},
};
use ui::ModalKind;

use crate::{page, plugins::Plugins};

const CONTAINER: &str = "modal-container";
/// The app has a page of its own for what this one shows.
const SETTINGS: &str = "mod-settings";
/// The dimmed area around the dialog, which closes it on a click.
const BACKDROP: &str = "modal-bg";

/// One dialog of a plugin, with the backdrop that the plugin and the theme give it.
pub(crate) struct PluginModal {
    plugins: WeakEntity<Plugins>,
    plugin: PluginId,
    run: u32,
    node: NodeId,
    view: Entity<DomView>,
    _subscriptions: [Subscription; 2],
}

fn has_class(document: &Document, node: NodeId, class: &str) -> bool {
    let element = document.element(node);
    element.is_some_and(|element| element.classes().any(|own| own == class))
}

fn open_modals(document: &Document) -> impl Iterator<Item = NodeId> {
    let children = page::body(document).map_or(&[][..], |body| document.children(body));
    children.iter().copied().filter(|node| {
        has_class(document, *node, CONTAINER) && !has_class(document, *node, SETTINGS)
    })
}

impl Plugins {
    /// Opens the dialogs that came with the last changes of a plugin's document, and shows what
    /// else is on its page.
    pub(crate) fn follow_page(&mut self, id: &PluginId, run: u32, cx: &mut Context<Self>) {
        let Some(running) = self.run_mut(id, run) else {
            return;
        };
        let document = running.document.read(cx).document();
        let has_page = page::body(document).is_some_and(|it| page::has_own_content(document, it));
        let open: Vec<_> = open_modals(document).collect();
        if std::mem::replace(&mut running.has_page, has_page) != has_page {
            cx.notify();
        }
        if open == running.modals {
            return;
        }
        let known = std::mem::replace(&mut running.modals, open.clone());
        cx.notify();
        for node in open.into_iter().filter(|node| !known.contains(node)) {
            let (plugins, id) = (cx.entity(), id.clone());
            self.in_window(cx, move |workspace, window, cx| {
                let modal = PluginModal::new(&plugins, &id, run, node, window, cx);
                if let Some(modal) = modal {
                    let name = plugins.read(cx).name(&id).to_owned();
                    workspace.open_modal(ModalKind::Bare, name, modal, window, cx);
                    // The settings window can be in front, where the user asked for the dialog.
                    let active = cx.active_window();
                    if active.is_some_and(|active| active != window.window_handle()) {
                        window.activate_window();
                    }
                }
            });
        }
    }

    fn has_modal(&self, id: &PluginId, run: u32, node: NodeId) -> bool {
        let running = self.running(id).filter(|running| running.run == run);
        running.is_some_and(|running| running.modals.contains(&node))
    }

    /// Lets the plugin close a dialog that the user dismissed.
    fn close_modal(&mut self, id: &PluginId, run: u32, node: NodeId, cx: &App) {
        if !self.has_modal(id, run, node) {
            return;
        }
        let Some(running) = self.run_mut(id, run) else {
            return;
        };
        let document = running.document.read(cx).document();
        let mut inside = document.descendants(node);
        let backdrop = inside.find(|(node, _)| has_class(document, *node, BACKDROP));
        if let (Some((backdrop, _)), Some(plugin)) = (backdrop, &running.plugin) {
            plugin.send(HostEvent::Dom(DomEvent::new("click", backdrop)));
        }
    }
}

impl PluginModal {
    fn new(
        plugins: &Entity<Plugins>,
        plugin: &PluginId,
        run: u32,
        node: NodeId,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        if !plugins.read(cx).has_modal(plugin, run, node) {
            return None;
        }
        let document = plugins.read(cx).document(plugin)?.clone();
        let resources = plugins.read(cx).resources(plugin)?;
        let view = cx.new(|cx| DomView::new(document, node, Sizing::Fill, resources, window, cx));
        plugins.update(cx, |plugins, cx| plugins.shows(plugin, &view, cx));
        Some(cx.new(|cx| Self {
            _subscriptions: [
                cx.observe(plugins, |this: &mut Self, plugins, cx| {
                    let plugins = plugins.read(cx);
                    if !plugins.has_modal(&this.plugin, this.run, this.node) {
                        cx.emit(DismissEvent);
                    }
                }),
                cx.on_release(|this, cx| {
                    let (plugin, run, node) = (this.plugin.clone(), this.run, this.node);
                    this.plugins
                        .update(cx, |plugins, cx| {
                            plugins.close_modal(&plugin, run, node, cx)
                        })
                        .ok();
                }),
            ],
            plugins: plugins.downgrade(),
            plugin: plugin.clone(),
            run,
            node,
            view,
        }))
    }
}

impl EventEmitter<DismissEvent> for PluginModal {}

impl Focusable for PluginModal {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.view.focus_handle(cx)
    }
}

impl Render for PluginModal {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("plugin-modal")
            .role(Role::Group)
            .track_focus(&self.view.focus_handle(cx))
            .size_full()
            .child(self.view.clone())
    }
}
