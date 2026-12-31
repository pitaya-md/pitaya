//! What plugins put on the page itself and not into one of their views, such as a list under a
//! field, a preview at the pointer, or what follows the pointer while it is dragged.

use std::time::Duration;

use dom_view::DomView;
use gpui::{
    AppContext, Context, DispatchPhase, Entity, IntoElement, MouseDownEvent, ParentElement, Render,
    Styled, Subscription, Task, WeakEntity, Window, canvas, div,
};
use plugin_host::{
    PluginId,
    dom::{Document, Element, NodeId, NodeKind},
};

use crate::plugins::{Plugins, RunningPlugin, viewport_of};

/// The app draws what these have: the views, the dialogs, the menu, which is native, and the
/// blocks in notes.
const DRAWN_ELSEWHERE: [&str; 4] = [
    "app-container",
    "modal-container",
    "menu",
    "markdown-preview-view",
];

/// How long a window has to keep its size before plugins hear of it.
const PAUSE: Duration = Duration::from_millis(100);

/// Which window the layer is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PagePlace {
    Workspace,
    /// The settings window, while it shows the settings of this plugin.
    Settings(PluginId),
}

/// Lies over a window and draws the pages of plugins.
pub(crate) struct PageLayer {
    plugins: WeakEntity<Plugins>,
    place: PagePlace,
    pages: Vec<Page>,
    fitting: Task<()>,
    _subscriptions: [Subscription; 3],
}

struct Page {
    plugin: PluginId,
    run: u32,
    view: Entity<DomView>,
}

fn is_drawn_elsewhere(element: &Element) -> bool {
    element
        .classes()
        .any(|class| DRAWN_ELSEWHERE.contains(&class))
}

pub(crate) fn body(document: &Document) -> Option<NodeId> {
    let mut nodes = document.descendants(NodeId::DOCUMENT);
    let is_body = |kind: &NodeKind| matches!(kind, NodeKind::Element(it) if *it.tag == *"body");
    nodes
        .find(|(_, node)| is_body(&node.kind))
        .map(|(body, _)| body)
}

/// Whether the plugin has something on its page that nothing else draws.
pub(crate) fn has_own_content(document: &Document, body: NodeId) -> bool {
    let children = document.children(body).iter();
    let mut elements = children.filter_map(|node| document.element(*node));
    elements.any(|element| !is_drawn_elsewhere(element))
}

impl Plugins {
    /// A page shows in the window that the user is in, which is the settings window while the
    /// plugin's settings are open there.
    pub(crate) fn page_place(
        &self,
        id: &PluginId,
        running: &RunningPlugin,
        cx: &gpui::App,
    ) -> PagePlace {
        let workspace = self.workspace.as_ref().map(|(_, window)| *window);
        if running.settings_page.is_some() && cx.active_window() != workspace {
            PagePlace::Settings(id.clone())
        } else {
            PagePlace::Workspace
        }
    }
}

impl PageLayer {
    pub(crate) fn new(
        plugins: &Entity<Plugins>,
        place: PagePlace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            plugins: plugins.downgrade(),
            place,
            pages: Vec::new(),
            _subscriptions: [
                cx.observe_in(plugins, window, |this, _, window, cx| {
                    this.follow(window, cx);
                }),
                cx.observe_window_activation(window, Self::follow),
                cx.observe_window_bounds(window, |this, window, cx| {
                    this.fit_later(window, cx);
                }),
            ],
            fitting: Task::ready(()),
        };
        this.follow(window, cx);
        this
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plugins) = self.plugins.upgrade() else {
            return;
        };
        plugins.update(cx, |plugins, cx| {
            plugins.fit(&self.place, viewport_of(window), cx);
        });
        let all = plugins.read(cx);
        let wanted = all.all_running().filter_map(|(id, running)| {
            let is_here = running.has_page && all.page_place(id, running, cx) == self.place;
            is_here.then(|| (id.clone(), running.run))
        });
        let wanted: Vec<_> = wanted.collect();
        let shown = self.pages.iter().map(|page| (&page.plugin, page.run));
        if shown.eq(wanted.iter().map(|(id, run)| (id, *run))) {
            return;
        }
        let mut old = std::mem::take(&mut self.pages);
        for (plugin, run) in wanted {
            let known = old
                .iter()
                .position(|page| page.plugin == plugin && page.run == run);
            if let Some(index) = known {
                self.pages.push(old.swap_remove(index));
            } else if let Some(view) = Self::open(&plugins, &plugin, window, cx) {
                self.pages.push(Page { plugin, run, view });
            }
        }
        cx.notify();
    }

    /// Waits for the user to let go of the window's edge, because all styles depend on the size.
    fn fit_later(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.fitting = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update_in(cx, Self::follow).ok();
        });
    }

    fn open(
        plugins: &Entity<Plugins>,
        id: &PluginId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<DomView>> {
        let all = plugins.read(cx);
        let document = all.document(id)?.clone();
        let resources = all.resources(id)?;
        let body = body(document.read(cx).document())?;
        let view =
            cx.new(|cx| DomView::page(document, body, is_drawn_elsewhere, resources, window, cx));
        plugins.update(cx, |plugins, cx| plugins.shows(id, &view, cx));
        Some(view)
    }

    /// Tells the plugins with something on their page of a press on what is not theirs.
    fn pressed(&self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let Some(plugins) = self.plugins.upgrade() else {
            return;
        };
        for page in &self.pages {
            if !plugins.read(cx).is_pressed(&page.plugin, cx) {
                page.view
                    .update(cx, |view, cx| view.clicked_elsewhere(event, cx));
            }
        }
    }
}

impl Render for PageLayer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layer = div().absolute().top_0().left_0().size_full();
        if self.pages.is_empty() {
            return layer;
        }
        let this = cx.weak_entity();
        let presses = canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let (this, event) = (this.clone(), event.clone());
                    // Only then the views know whether the press was on them.
                    cx.defer(move |cx| {
                        this.update(cx, |this, cx| this.pressed(&event, cx)).ok();
                    });
                });
            },
        );
        let pages = self.pages.iter().map(|page| {
            let page = page.view.clone();
            div().absolute().top_0().left_0().size_full().child(page)
        });
        layer.child(presses).children(pages)
    }
}
