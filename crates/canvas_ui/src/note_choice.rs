use gpui::{App, AppContext, Context, SharedString, Task, WeakEntity, Window};
use language::tr;
use live_index::{FoundNote, LiveIndex, NoteSearch};
use ui::{IconName, ListRow, ModalKind};
use workspace::{Picker, PickerDelegate, Workspace};

use crate::CanvasTab;

/// Finds the note that goes into a new card.
pub(crate) struct NoteChoice {
    notes: NoteSearch,
    tab: WeakEntity<CanvasTab>,
}

impl NoteChoice {
    pub fn open(
        tab: WeakEntity<CanvasTab>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let notes = NoteSearch::new(LiveIndex::of(workspace.vault(), cx));
        let picker = cx.new(|cx| Picker::new(Self { notes, tab }, window, cx));
        workspace.open_modal(ModalKind::Command, tr!("Add Note"), picker, window, cx);
    }
}

impl PickerDelegate for NoteChoice {
    type Match = FoundNote;

    fn placeholder(&self) -> SharedString {
        tr!("Add a note to the canvas").into()
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        tr!("No note has this name").into()
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<FoundNote>> {
        self.notes.find(query, Vec::new(), cx)
    }

    fn row(&self, index: usize, found: &FoundNote) -> ListRow {
        ListRow::new(index, notes_index::file_label(&found.path).to_owned())
            .icon(IconName::Note)
            .highlights(found.marks.clone())
    }

    fn verb(&self) -> SharedString {
        tr!("Add").into()
    }

    fn choose(&mut self, found: &FoundNote, _: &mut Window, cx: &mut App) {
        self.tab
            .update(cx, |tab, cx| tab.add_file(&found.path, cx))
            .ok();
    }
}
