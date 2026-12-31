//! What plugins show in the status bar.

use dom_view::{DomView, Sizing};
use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Subscription, Window,
    div,
};
use plugin_host::{PluginId, StatusSide, dom::NodeId};
use ui::rems_from_px;
use workspace::{ActiveItem, OpenVault, StatusItem};

use crate::plugins::Plugins;

/// The items of one plugin at one side.
pub(crate) struct PluginStatus {
    plugin: PluginId,
    side: StatusSide,
    plugins: Entity<Plugins>,
    items: Vec<(NodeId, Entity<DomView>)>,
    _subscription: Subscription,
}

impl PluginStatus {
    pub(crate) fn new(
        plugin: PluginId,
        side: StatusSide,
        vault: &Entity<OpenVault>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let plugins = Plugins::of(vault, cx);
        let _subscription = cx.observe_in(&plugins, window, |this, _, window, cx| {
            this.follow(window, cx);
        });
        let mut this = Self {
            plugin,
            side,
            plugins,
            items: Vec::new(),
            _subscription,
        };
        this.follow(window, cx);
        this
    }

    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let plugins = self.plugins.read(cx);
        let running = plugins.running(&self.plugin);
        let items = running.into_iter().flat_map(|it| &it.status_items);
        let own = items.filter(|(_, side)| *side == self.side);
        let nodes: Vec<_> = own.map(|(node, _)| *node).collect();
        if self
            .items
            .iter()
            .map(|(node, _)| *node)
            .eq(nodes.iter().copied())
        {
            return;
        }
        let Some((document, resources)) = running
            .map(|running| running.document.clone())
            .zip(plugins.resources(&self.plugin))
        else {
            self.items.clear();
            cx.notify();
            return;
        };
        let items = nodes.into_iter().map(|node| {
            let (document, resources) = (document.clone(), resources.clone());
            let view =
                cx.new(|cx| DomView::new(document, node, Sizing::Hug, resources, window, cx));
            self.plugins
                .update(cx, |plugins, cx| plugins.shows(&self.plugin, &view, cx));
            (node, view)
        });
        self.items = items.collect();
        cx.notify();
    }
}

impl StatusItem for PluginStatus {
    fn active_item_changed(
        &mut self,
        _: Option<&ActiveItem>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }
}

impl Render for PluginStatus {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let items = self.items.iter().map(|(_, view)| view.clone());
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(12.0))
            .children(items)
    }
}
