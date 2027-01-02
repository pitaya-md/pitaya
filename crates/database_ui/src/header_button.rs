use gpui::{
    Context, Entity, IntoElement, ParentElement, Render, Subscription, WeakEntity, Window, div,
};
use language::tr;
use live_index::LiveIndex;
use ui::{Button, ButtonVariant, ControlSize, IconName};
use workspace::{Document, HeadedNote, Workspace};

use crate::{folders::open_folder, open_database::is_database};

/// The button at the top of a note with the settings of a database, which shows the database.
pub(crate) struct HeaderButton {
    document: Entity<Document>,
    index: Entity<LiveIndex>,
    workspace: WeakEntity<Workspace>,
    _subscriptions: [Subscription; 2],
}

impl HeaderButton {
    pub fn new(note: HeadedNote, cx: &mut Context<Self>) -> Self {
        let index = LiveIndex::of(&note.vault, cx);
        Self {
            _subscriptions: [
                cx.observe(&index, |_, _, cx| cx.notify()),
                cx.observe(&note.document, |_, _, cx| cx.notify()),
            ],
            document: note.document,
            index,
            workspace: note.workspace,
        }
    }
}

impl Render for HeaderButton {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let note = self.document.read(cx).path().clone();
        let index = self.index.read(cx);
        let settings = index.snapshot().and_then(|notes| notes.note(&note));
        let folder = note
            .parent()
            .filter(|_| settings.is_some_and(|note| is_database(note)));
        let button = folder.map(|folder| {
            let workspace = self.workspace.clone();
            Button::new("open-database", tr!("Open Database"))
                .icon(IconName::Table)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .on_click(move |_, window, cx| {
                    workspace
                        .update(cx, |workspace, cx| {
                            open_folder(workspace, &folder, window, cx)
                        })
                        .ok();
                })
        });
        div().children(button)
    }
}
