use std::sync::Arc;

use gpui::{AnyView, App, Entity, Render, Window};

use crate::{
    open_vault::OpenVault,
    registry::{Registered, Registry},
};

type Open = dyn Fn(&Entity<OpenVault>, &mut Window, &mut App) -> AnyView;

/// Something that draws over the whole window, below its dialogs and notices. It must let the
/// pointer through where it draws nothing.
pub struct WindowLayer {
    id: Arc<str>,
    open: Box<Open>,
}

/// Everything that draws over the windows of vaults. A window has those that were there when it
/// opened.
pub type WindowLayers = Registry<WindowLayer>;

impl Registered for WindowLayer {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl WindowLayer {
    pub fn new<V: Render>(
        id: impl Into<Arc<str>>,
        open: impl Fn(&Entity<OpenVault>, &mut Window, &mut App) -> Entity<V> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            open: Box::new(move |vault, window, cx| open(vault, window, cx).into()),
        }
    }

    pub(crate) fn open_all(
        vault: &Entity<OpenVault>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyView> {
        let layers = WindowLayers::all(cx).to_vec();
        let views = layers.iter().map(|layer| (layer.open)(vault, window, cx));
        views.collect()
    }
}
