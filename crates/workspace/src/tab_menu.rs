//! What others add to the context menu of a tab.

use std::sync::Arc;

use gpui::{App, Entity};
use ui::AddItems;

use crate::{Location, OpenVault, Registered, Registry, TabId};

type Ask = dyn Fn(&TabId, &Location, &Entity<OpenVault>, &mut App) -> Option<AddItems>;

/// Something with items for the context menu of tabs, such as those that plugins declare. A command
/// is simpler where it is enough.
pub struct TabMenuExtension {
    id: Arc<str>,
    ask: Box<Ask>,
}

/// Everything that adds to the context menu of tabs.
pub type TabMenuExtensions = Registry<TabMenuExtension>;

impl Registered for TabMenuExtension {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl TabMenuExtension {
    pub fn new(
        id: impl Into<Arc<str>>,
        ask: impl Fn(&TabId, &Location, &Entity<OpenVault>, &mut App) -> Option<AddItems> + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            ask: Box::new(ask),
        }
    }
}

pub(crate) fn add_to(
    menu: ui::Menu,
    tab: &TabId,
    location: &Location,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> ui::Menu {
    let extensions = TabMenuExtensions::all(cx).to_vec();
    let asked = extensions
        .iter()
        .filter_map(|extension| (extension.ask)(tab, location, vault, cx));
    asked.fold(menu, |menu, add| add(menu.separator()))
}
