use std::sync::Arc;

use gpui::{App, Entity, Task};
use ui::{AddItems, LateItems};
use vault::VaultPath;

use crate::{
    open_vault::OpenVault,
    registry::{Registered, Registry},
};

type Ask = dyn Fn(&VaultPath, &Entity<OpenVault>, &mut App) -> Option<Task<Option<AddItems>>>;

/// Something with items for the context menu of files and folders that it learns only when a person
/// asks for the menu, such as the items of plugins. A command is simpler where it is enough.
pub struct FileMenuExtension {
    id: Arc<str>,
    ask: Box<Ask>,
}

/// Everything that adds to the context menu of files and folders.
pub type FileMenuExtensions = Registry<FileMenuExtension>;

impl Registered for FileMenuExtension {
    fn id(&self) -> &Arc<str> {
        &self.id
    }
}

impl FileMenuExtension {
    /// The menu opens only after the task that `ask` returns, so it must end soon. Without a task
    /// the menu opens at once.
    pub fn new(
        id: impl Into<Arc<str>>,
        ask: impl Fn(&VaultPath, &Entity<OpenVault>, &mut App) -> Option<Task<Option<AddItems>>>
        + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            ask: Box::new(ask),
        }
    }
}

/// Asks the extensions what they add to the menu of a file that opens next.
pub(crate) fn ask(
    items: &LateItems,
    path: &VaultPath,
    vault: &Entity<OpenVault>,
    cx: &mut App,
) -> Option<Task<()>> {
    let extensions = FileMenuExtensions::all(cx).to_vec();
    let asked = extensions
        .iter()
        .filter_map(|extension| (extension.ask)(path, vault, cx))
        .collect();
    items.wait_for(asked, cx)
}
