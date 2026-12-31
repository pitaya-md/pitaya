use gpui::{App, AppContext, Context, Entity, Subscription, WeakEntity};
use live_index::{Answered, IndexQuery, LiveIndex};
use notes_index::Snapshot;
use properties::database::is_database_note_path;
use ui::IconName;
use workspace::{FolderPage, FolderPages, OpenVault};

use crate::open_database::is_database;

/// Tells every open vault which of its folders are databases, so that each shows as one item.
pub(crate) fn init(cx: &mut App) {
    cx.observe_new::<OpenVault>(|_, _, cx| {
        let vault = cx.entity();
        cx.defer(move |cx| {
            let pages = cx.new(|cx| DatabaseFolders::new(&vault, cx));
            // Goes away with the vault.
            cx.observe_release(&vault, move |_, _| drop(pages)).detach();
        });
    })
    .detach();
}

struct DatabaseFolders {
    vault: WeakEntity<OpenVault>,
    _pages: Entity<IndexQuery<Option<FolderPages>>>,
    _changes: [Subscription; 2],
}

impl DatabaseFolders {
    fn new(vault: &Entity<OpenVault>, cx: &mut Context<Self>) -> Self {
        let index = LiveIndex::of(vault, cx);
        let pages = cx.new(|cx| IndexQuery::new(&index, pages, cx));
        pages.update(cx, IndexQuery::refresh);
        Self {
            _changes: [
                cx.observe(&pages, |_, pages, cx| pages.update(cx, IndexQuery::refresh)),
                cx.subscribe(&pages, |this, pages, _: &Answered, cx| {
                    let Some(pages) = pages.read(cx).latest().cloned().flatten() else {
                        return;
                    };
                    this.vault
                        .update(cx, |vault, cx| vault.set_folder_pages(pages, cx))
                        .ok();
                }),
            ],
            vault: vault.downgrade(),
            _pages: pages,
        }
    }
}

/// Nothing while notes wait to be read, because a database would turn into a folder meanwhile.
fn pages(notes: &Snapshot) -> Option<FolderPages> {
    let databases = notes
        .notes()
        .filter(|(path, note)| is_database_note_path(path.as_str()) && is_database(note));
    let pages = databases.filter_map(|(note, _)| {
        let page = FolderPage {
            note: note.clone(),
            icon: IconName::Table,
        };
        Some((note.parent()?, page))
    });
    (notes.waiting() == 0).then(|| pages.collect())
}
