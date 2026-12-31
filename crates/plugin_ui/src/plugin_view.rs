//! A view of a plugin, as a tab or as a panel in a sidebar.

use dom_view::{DomView, Sizing};
use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled,
    Subscription, Task, Window, accesskit::Role, div,
};
use plugin_host::PluginId;
use ui::{Label, Tone, rems_from_px};
use vault::VaultPath;
use workspace::{Item, ItemEvent, OpenItem, OpenPanel, Panel, PanelEvent};

use crate::{leaves::LeafId, plugins::Plugins};

/// Shows one leaf of a plugin, and waits for one while the plugin has none.
pub struct PluginView {
    plugins: Entity<Plugins>,
    plugin: PluginId,
    view_type: String,
    place: Place,
    shown: Option<Shown>,
    /// Whether the plugin was asked for a view.
    has_asked: bool,
    focus: FocusHandle,
    _subscriptions: [Subscription; 2],
}

/// Which leaves the view may show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Tab(Option<VaultPath>),
    Panel,
}

struct Shown {
    leaf: LeafId,
    /// Whether it was on the screen.
    was_drawn: bool,
    title: SharedString,
    view: Entity<DomView>,
}

impl PluginView {
    pub(crate) fn open_tab(
        plugin: &PluginId,
        view_type: &str,
        request: OpenItem,
        window: &mut Window,
        cx: &mut App,
    ) -> Task<anyhow::Result<Entity<Self>>> {
        let plugins = Plugins::of(&request.vault, cx);
        let place = Place::Tab(request.location.path);
        let view = cx.new(|cx| Self::new(plugins, plugin, view_type, place, window, cx));
        Task::ready(Ok(view))
    }

    pub(crate) fn open_panel(
        plugin: &PluginId,
        view_type: &str,
        request: OpenPanel,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let plugins = Plugins::of(&request.vault, cx);
        cx.new(|cx| Self::new(plugins, plugin, view_type, Place::Panel, window, cx))
    }

    fn new(
        plugins: Entity<Plugins>,
        plugin: &PluginId,
        view_type: &str,
        place: Place,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let subscriptions = [
            cx.observe_in(&plugins, window, |this, _, window, cx| {
                this.follow(window, cx);
            }),
            cx.on_release(|this, cx| {
                if let Some(shown) = this.shown.take() {
                    let plugin = this.plugin.clone();
                    this.plugins.update(cx, |plugins, _| {
                        plugins.close_leaf(&plugin, &shown.leaf);
                    });
                }
            }),
        ];
        let mut this = Self {
            plugins,
            plugin: plugin.clone(),
            view_type: view_type.to_owned(),
            place,
            shown: None,
            has_asked: false,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        this.follow(window, cx);
        this
    }

    /// Lets go of a leaf that is gone and takes one that nobody shows.
    fn follow(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let plugins = self.plugins.read(cx);
        if let Some(shown) = &mut self.shown {
            if let Some(title) = plugins.leaf_title(&self.plugin, &shown.leaf) {
                if shown.title.as_ref() != title {
                    shown.title = title.to_owned().into();
                    cx.emit(ItemEvent::Changed);
                    cx.notify();
                }
                return;
            }
            // A plugin that closed the leaf itself wants no other, and its tab goes away soon.
            self.has_asked = plugins.is_current(&self.plugin, &shown.leaf);
            self.shown = None;
            cx.emit(ItemEvent::Changed);
            cx.notify();
        }

        let (plugin, view_type) = (self.plugin.clone(), self.view_type.clone());
        let place = self.place.clone();
        let taken = self.plugins.update(cx, |plugins, _| {
            let taken = plugins.take_leaf(&plugin, &view_type, &place)?;
            Some((taken, plugins.resources(&plugin)?))
        });
        if let Some((taken, resources)) = taken {
            let had_focus = self.focus.is_focused(window);
            let (document, node) = (taken.document, taken.node);
            let view =
                cx.new(|cx| DomView::new(document, node, Sizing::Fill, resources, window, cx));
            self.plugins
                .update(cx, |plugins, cx| plugins.shows(&plugin, &view, cx));
            if had_focus {
                window.focus(&view.focus_handle(cx), cx);
            }
            self.shown = Some(Shown {
                leaf: taken.leaf,
                was_drawn: false,
                title: taken.title.into(),
                view,
            });
            cx.emit(ItemEvent::Changed);
            cx.notify();
        } else if matches!(self.place, Place::Tab(_)) && !self.has_asked {
            let path = match &self.place {
                Place::Tab(path) => path.clone(),
                Place::Panel => None,
            };
            self.has_asked = self.plugins.update(cx, |plugins, cx| {
                plugins.ask_for_view(&plugin, &view_type, path.as_ref(), cx)
            });
        }
    }

    pub(crate) fn leaf(&self) -> Option<(PluginId, LeafId)> {
        Some((self.plugin.clone(), self.shown.as_ref()?.leaf.clone()))
    }

    /// What the plugin draws, once it does.
    pub fn view(&self) -> Option<&Entity<DomView>> {
        Some(&self.shown.as_ref()?.view)
    }
}

impl EventEmitter<ItemEvent> for PluginView {}
impl EventEmitter<PanelEvent> for PluginView {}

impl Focusable for PluginView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.shown {
            Some(shown) => shown.view.focus_handle(cx),
            None => self.focus.clone(),
        }
    }
}

impl Item for PluginView {
    fn title(&self, _: &App) -> SharedString {
        match &self.shown {
            Some(shown) => shown.title.clone(),
            None => self.view_type.clone().into(),
        }
    }
}

impl Panel for PluginView {}

impl Render for PluginView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .id("plugin-view")
            .role(Role::Group)
            .aria_label(self.title(cx))
            .track_focus(&self.focus_handle(cx))
            .size_full();
        match &mut self.shown {
            Some(shown) => {
                if !std::mem::replace(&mut shown.was_drawn, true) {
                    self.plugins.read(cx).leaf_shown(&self.plugin, &shown.leaf);
                }
                page.child(shown.view.clone())
            }
            None => {
                let text = self.plugins.read(cx).why_no_view(&self.plugin);
                page.flex()
                    .items_center()
                    .justify_center()
                    .p(rems_from_px(16.))
                    .child(Label::new(text).tone(Tone::Muted))
            }
        }
    }
}
