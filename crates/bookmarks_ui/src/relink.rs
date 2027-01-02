use gpui::{App, Context, Entity, SharedString, Task, WeakEntity, Window};
use language::tr;
use live_index::{FoundNote, LiveIndex, NoteSearch, title};
use notes_index::Bookmarks;
use ui::ListRow;
use vault::VaultPath;
use workspace::{Picker, PickerDelegate, Workspace};

/// Has the user say where the note of a bookmark went.
pub struct NoteChoice {
    lost: VaultPath,
    index: Entity<LiveIndex>,
    workspace: WeakEntity<Workspace>,
    notes: NoteSearch,
}

impl NoteChoice {
    pub fn new(
        lost: VaultPath,
        index: Entity<LiveIndex>,
        workspace: WeakEntity<Workspace>,
    ) -> Self {
        Self {
            lost,
            notes: NoteSearch::new(index.clone()),
            index,
            workspace,
        }
    }
}

impl PickerDelegate for NoteChoice {
    type Match = FoundNote;

    fn placeholder(&self) -> SharedString {
        tr!("Where is “{lost}” now?", lost = title(&self.lost)).into()
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        tr!("No note has this name").into()
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<FoundNote>> {
        self.notes.find(query, Vec::new(), cx)
    }

    fn row(&self, index: usize, found: &FoundNote) -> ListRow {
        ListRow::new(index, notes_index::file_label(&found.path).to_owned())
            .highlights(found.marks.clone())
    }

    fn choose(&mut self, found: &FoundNote, _: &mut Window, cx: &mut App) {
        let (lost, path) = (self.lost.clone(), found.path.clone());
        crate::change(
            &self.index,
            move |vault| Bookmarks::rename(vault, &lost, &path),
            None,
            self.workspace.clone(),
            cx,
        );
    }
}
