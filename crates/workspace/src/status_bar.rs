use std::{rc::Rc, sync::Arc};

use gpui::{AnyView, App, Context, Entity, Render, WeakEntity, Window};

use crate::{
    item::ActiveItem,
    open_vault::OpenVault,
    registry::{Registered, Registry},
    workspace_view::Workspace,
};

/// The end of the status bar that an item is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusPlace {
    Start,
    End,
}

/// Something in the status bar, such as the number of words. A [`StatusItemKind`] makes one for
/// every window. There is no status bar without items.
pub trait StatusItem: Render {
    /// Another tab shows, or the one that shows has loaded.
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
}

/// What a status item is made of. The workspace cannot be read before the item is there.
pub struct OpenStatusItem {
    pub vault: Entity<OpenVault>,
    pub workspace: WeakEntity<Workspace>,
}

type Open = dyn Fn(OpenStatusItem, &mut Window, &mut App) -> Rc<dyn StatusItemHandle>;

pub struct StatusItemKind {
    id: Arc<str>,
    place: StatusPlace,
    shows_while_writing: bool,
    open: Box<Open>,
}

/// Everything that the status bar has.
pub type StatusItemKinds = Registry<StatusItemKind>;

impl Registered for StatusItemKind {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl StatusItemKind {
    pub fn new<S: StatusItem>(
        id: impl Into<Arc<str>>,
        place: StatusPlace,
        open: impl Fn(OpenStatusItem, &mut Window, &mut App) -> Entity<S> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            place,
            shows_while_writing: false,
            open: Box::new(move |request, window, cx| Rc::new(open(request, window, cx))),
        }
    }

    /// Leaves the item in the status bar when the window shows only the note.
    pub fn show_while_writing(mut self) -> Self {
        self.shows_while_writing = true;
        self
    }

    pub(crate) fn shows_while_writing(&self) -> bool {
        self.shows_while_writing
    }

    pub(crate) fn place(&self) -> StatusPlace {
        self.place
    }

    pub(crate) fn open(
        &self,
        request: OpenStatusItem,
        window: &mut Window,
        cx: &mut App,
    ) -> Rc<dyn StatusItemHandle> {
        (self.open)(request, window, cx)
    }
}

/// A [`StatusItem`] of any kind.
pub(crate) trait StatusItemHandle: 'static {
    fn view(&self) -> AnyView;
    fn active_item_changed(&self, active: Option<&ActiveItem>, window: &mut Window, cx: &mut App);
}

impl<S: StatusItem> StatusItemHandle for Entity<S> {
    fn view(&self) -> AnyView {
        self.clone().into()
    }

    fn active_item_changed(&self, active: Option<&ActiveItem>, window: &mut Window, cx: &mut App) {
        self.update(cx, |status, cx| {
            status.active_item_changed(active, window, cx);
        });
    }
}
