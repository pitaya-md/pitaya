use std::sync::Arc;

use gpui::{App, Entity, SharedString};
use ui::IconName;

use crate::{
    open_vault::OpenVault,
    panel::{OpenBadge, PanelBadge},
    registry::{Registered, Registry},
};

/// A button between the views of the left sidebar that opens a tab and leaves the sidebar as it is.
pub struct SidebarLink {
    id: Arc<str>,
    title: SharedString,
    icon: IconName,
    command: Arc<str>,
    kind: Arc<str>,
    after: Option<Arc<str>>,
    badge: Option<Box<OpenBadge>>,
}

/// Every [`SidebarLink`] that the app has.
pub type SidebarLinks = Registry<SidebarLink>;

impl Registered for SidebarLink {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl SidebarLink {
    /// `command` is the id of the [`Command`](crate::Command) that opens a tab of `kind`, an
    /// [`ItemKind`](crate::ItemKind). The button is marked while such a tab shows.
    pub fn new(
        id: impl Into<Arc<str>>,
        title: impl Into<SharedString>,
        icon: IconName,
        kind: impl Into<Arc<str>>,
        command: impl Into<Arc<str>>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon,
            command: command.into(),
            kind: kind.into(),
            after: None,
            badge: None,
        }
    }

    /// Puts the button below the one of a panel. Without it, the button comes last.
    pub fn after(mut self, panel: impl Into<Arc<str>>) -> Self {
        self.after = Some(panel.into());
        self
    }

    /// Every window asks for a badge and shows what it says.
    pub fn badge(
        mut self,
        open: impl Fn(&Entity<OpenVault>, &mut App) -> Entity<PanelBadge> + 'static,
    ) -> Self {
        self.badge = Some(Box::new(open));
        self
    }

    pub(crate) fn title(&self) -> &SharedString {
        &self.title
    }

    pub(crate) fn icon(&self) -> IconName {
        self.icon
    }

    pub(crate) fn command(&self) -> &str {
        &self.command
    }

    pub(crate) fn kind(&self) -> &Arc<str> {
        &self.kind
    }

    pub(crate) fn panel_before(&self) -> Option<&Arc<str>> {
        self.after.as_ref()
    }

    pub(crate) fn open_badge(
        &self,
        vault: &Entity<OpenVault>,
        cx: &mut App,
    ) -> Option<Entity<PanelBadge>> {
        self.badge.as_ref().map(|open| open(vault, cx))
    }
}
