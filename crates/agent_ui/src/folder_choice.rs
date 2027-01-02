use gpui::{App, AppContext, Entity, SharedString, WeakEntity, Window};
use language::tr;
use property_ui::{Choice, ChoiceList};
use ui::{Button, IconName, Popover};
use vault::VaultPath;

use crate::AgentMemory;

/// A button that opens the folders of which an agent can be given one. It closes with the choice.
pub struct FolderChoice {
    memory: WeakEntity<AgentMemory>,
    trigger: Button,
    title: SharedString,
}

impl FolderChoice {
    pub fn new(
        memory: &Entity<AgentMemory>,
        trigger: Button,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            memory: memory.downgrade(),
            trigger,
            title: title.into(),
        }
    }

    pub fn show(self, choose: impl Fn(&VaultPath, &mut App) + Clone + 'static) -> Popover {
        let Self {
            memory,
            trigger,
            title,
        } = self;
        Popover::new(trigger, move |window, cx| {
            let (memory, choose) = (memory.clone(), choose.clone());
            let find = move |query: &str, cx: &App| {
                let Some(memory) = memory.upgrade() else {
                    return Vec::new();
                };
                let folders = memory.read(cx).folders(query, cx).into_iter();
                let choice = |path: VaultPath| Choice {
                    icon: Some(IconName::Folder),
                    ..Choice::new(path.clone(), path.to_string())
                };
                folders.map(choice).collect()
            };
            let choose = move |folder: &VaultPath, _: &mut Window, cx: &mut App| choose(folder, cx);
            let title = title.clone();
            cx.new(|cx| {
                ChoiceList::new(tr!("Find a folder"), find, choose, window, cx).title(title)
            })
        })
        .compact()
    }
}
