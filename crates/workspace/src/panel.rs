use std::{any::TypeId, rc::Rc, sync::Arc};

use gpui::{
    AnyView, App, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, Render,
    SharedString, Subscription, WeakEntity, Window,
};
use language::Name;
use serde_json::Value;
use ui::IconName;
use vault::VaultPath;

use crate::{
    item::ActiveItem,
    open_vault::OpenVault,
    registry::{Registered, Registry},
    workspace_view::Workspace,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// A view in a sidebar, such as the file tree. A [`PanelKind`] makes one for every window. A
/// sidebar shows one of its panels.
pub trait Panel: Render + Focusable + EventEmitter<PanelEvent> {
    /// Another tab shows, or the one that shows has loaded.
    fn active_item_changed(
        &mut self,
        _: Option<&ActiveItem>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    /// Takes the focus, because the user asked for the panel.
    fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus_handle(cx), cx);
    }

    /// What commands for files are about while the panel has the focus.
    fn target(&self, _: &App) -> PanelTarget {
        PanelTarget::ActiveItem
    }

    /// The height that a [`section`](PanelKind::section) needs for all it has. `None` for one that
    /// takes the room that is left. A section of no height is not there.
    fn section_height(&self, _: &App) -> Option<Pixels> {
        None
    }

    /// What to keep for the next time. A new panel finds it in [`OpenPanel::state`].
    fn state(&self, _: &App) -> Value {
        Value::Null
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PanelEvent {
    StateChanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PanelTarget {
    /// The file in the active tab.
    ActiveItem,
    /// What is selected in the panel, if anything is.
    Selection(Option<VaultPath>),
}

/// What a panel is made of. The workspace cannot be read before the panel is there.
pub struct OpenPanel {
    pub state: Value,
    pub vault: Entity<OpenVault>,
    pub workspace: WeakEntity<Workspace>,
}

/// A few words next to the title of a panel or a [`SidebarLink`](crate::SidebarLink) where the user
/// chooses one, such as `3 due`. They show while the panel is closed too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelBadge(pub Option<SharedString>);

pub(crate) type OpenBadge = dyn Fn(&Entity<OpenVault>, &mut App) -> Entity<PanelBadge>;
type OnPanelEvent = dyn FnMut(PanelEvent, &mut App);
type Open = dyn Fn(OpenPanel, &mut Window, &mut App) -> Rc<dyn PanelHandle>;

/// A panel that every window has in a sidebar.
pub struct PanelKind {
    id: Arc<str>,
    title: Name,
    icon: IconName,
    side: Side,
    open: Box<Open>,
    badge: Option<Box<OpenBadge>>,
    is_section: bool,
}

/// Every panel that the app has.
pub type PanelKinds = Registry<PanelKind>;

impl Registered for PanelKind {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl PanelKind {
    pub fn new<P: Panel>(
        id: impl Into<Arc<str>>,
        title: impl Into<Name>,
        icon: IconName,
        side: Side,
        open: impl Fn(OpenPanel, &mut Window, &mut App) -> Entity<P> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon,
            side,
            open: Box::new(move |request, window, cx| Rc::new(open(request, window, cx))),
            badge: None,
            is_section: false,
        }
    }

    /// Always shows the panel in the left sidebar, under its title. The other panels of that side
    /// open one at a time between the sidebar and the note.
    pub fn section(mut self) -> Self {
        self.is_section = true;
        self
    }

    pub(crate) fn is_section(&self) -> bool {
        self.is_section
    }

    /// Every window asks for a badge and shows what it says.
    pub fn badge(
        mut self,
        open: impl Fn(&Entity<OpenVault>, &mut App) -> Entity<PanelBadge> + 'static,
    ) -> Self {
        self.badge = Some(Box::new(open));
        self
    }

    pub fn title(&self) -> SharedString {
        self.title.text()
    }

    pub fn icon(&self) -> IconName {
        self.icon
    }

    pub fn side(&self) -> Side {
        self.side
    }

    pub(crate) fn open_badge(
        &self,
        vault: &Entity<OpenVault>,
        cx: &mut App,
    ) -> Option<Entity<PanelBadge>> {
        self.badge.as_ref().map(|open| open(vault, cx))
    }

    pub(crate) fn open(
        &self,
        request: OpenPanel,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<dyn PanelHandle> {
        (self.open)(request, window, cx)
    }
}

/// A [`Panel`] of any kind.
pub(crate) trait PanelHandle: 'static {
    fn view(&self) -> AnyView;
    fn focus_handle(&self, cx: &App) -> FocusHandle;
    fn active_item_changed(&self, active: Option<&ActiveItem>, window: &mut Window, cx: &mut App);
    fn focus(&self, window: &mut Window, cx: &mut App);
    fn target(&self, cx: &App) -> PanelTarget;
    fn state(&self, cx: &App) -> Value;
    fn section_height(&self, cx: &App) -> Option<Pixels>;
    fn subscribe(&self, cx: &mut App, on_event: Box<OnPanelEvent>) -> Subscription;
}

impl<P: Panel> PanelHandle for Entity<P> {
    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.read(cx).focus_handle(cx)
    }

    fn active_item_changed(&self, active: Option<&ActiveItem>, window: &mut Window, cx: &mut App) {
        self.update(cx, |panel, cx| {
            panel.active_item_changed(active, window, cx);
        });
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        self.update(cx, |panel, cx| panel.focus(window, cx));
    }

    fn target(&self, cx: &App) -> PanelTarget {
        self.read(cx).target(cx)
    }

    fn state(&self, cx: &App) -> Value {
        self.read(cx).state(cx)
    }

    fn section_height(&self, cx: &App) -> Option<Pixels> {
        self.read(cx).section_height(cx)
    }

    fn subscribe(&self, cx: &mut App, mut on_event: Box<OnPanelEvent>) -> Subscription {
        cx.subscribe(self, move |_, event, cx| on_event(*event, cx))
    }
}

impl dyn PanelHandle {
    pub fn downcast<P: Panel>(&self) -> Option<Entity<P>> {
        let view = self.view();
        (view.entity_type() == TypeId::of::<P>())
            .then(|| view.downcast().ok())
            .flatten()
    }
}
