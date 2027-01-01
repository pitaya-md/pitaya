use std::sync::Arc;

use gpui::{App, Context, Entity, Pixels, Point, Task, TaskExt, Window};
use ui::{AddItems, LateItems};
use vault::VaultPath;

use crate::{
    commands::{Commands, MenuAbout},
    open_vault::OpenVault,
    registry::{Registered, Registry},
    workspace_view::Workspace,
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

impl Workspace {
    /// Opens the context menu of a file at a point in the window. Its commands are about what
    /// [`target`](Self::target) says, so the item that shows it has to choose the file first.
    pub fn show_file_menu(
        &self,
        path: &VaultPath,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (items, path) = (LateItems::default(), path.clone());
        let (vault, floating) = (self.vault().clone(), self.floating_menu().clone());
        let asked = ask(&items, &path, &vault, cx);
        let show = move |window: &mut Window, cx: &mut App| {
            let about = MenuAbout::of(&path, &vault, cx);
            floating.update(cx, |floating, cx| {
                let file = Some((&path, &vault));
                let menu = |menu, cx: &mut App| {
                    items.add_to(Commands::add_to_file_menu(menu, about, file, cx))
                };
                floating.show(menu, position, window, cx);
            });
        };
        let Some(asked) = asked else {
            return window.defer(cx, show);
        };
        cx.spawn_in(window, async move |_, cx| {
            asked.await;
            cx.update(show)
        })
        .detach_and_log_err(cx);
    }
}
