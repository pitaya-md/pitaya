use gpui::{App, AppContext, Context, SharedString, Task, WeakEntity, Window};
use language::tr;
use live_index::{FoundNote, LiveIndex, NoteSearch};
use ui::{IconName, Label, LabelSize, ListRow, ModalKind, Tone};
use vault::VaultPath;
use workspace::{Picker, PickerDelegate, Workspace};

use crate::PipPanel;

/// Attaches notes to the next question and leaves them out again.
pub(crate) struct NoteChoice {
    notes: NoteSearch,
    panel: WeakEntity<PipPanel>,
}

pub(crate) struct Choice {
    note: FoundNote,
    is_attached: bool,
}

impl NoteChoice {
    pub fn open(
        panel: WeakEntity<PipPanel>,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let index = LiveIndex::of(workspace.vault(), cx);
        let choice = Self {
            notes: NoteSearch::new(index),
            panel: panel.clone(),
        };
        let picker = cx.new(|cx| {
            if let Some(panel) = panel.upgrade() {
                let mut shown = panel.read(cx).attached(cx);
                cx.observe_in(
                    &panel,
                    window,
                    move |picker: &mut Picker<Self>, panel, window, cx| {
                        let attached = panel.read(cx).attached(cx);
                        if attached != shown {
                            shown = attached;
                            picker.refresh(window, cx);
                        }
                    },
                )
                .detach();
            }
            Picker::new(choice, window, cx)
        });
        workspace.open_modal(ModalKind::Command, tr!("Attach Notes"), picker, window, cx);
    }

    fn attached(&self, cx: &App) -> Vec<VaultPath> {
        let panel = self.panel.upgrade();
        panel.map_or_else(Vec::new, |panel| panel.read(cx).attached(cx))
    }
}

impl PickerDelegate for NoteChoice {
    type Match = Choice;

    fn placeholder(&self) -> SharedString {
        tr!("Attach notes for Pip").into()
    }

    fn empty_text(&self, _: &str, _: &App) -> SharedString {
        tr!("No note has this name").into()
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<Choice>> {
        let attached = self.attached(cx);
        let found = self.notes.find(query, attached.clone(), cx);
        cx.background_spawn(async move {
            let choice = |note: FoundNote| Choice {
                is_attached: attached.contains(&note.path),
                note,
            };
            found.await.into_iter().map(choice).collect()
        })
    }

    fn row(&self, index: usize, found: &Choice) -> ListRow {
        let state = match found.is_attached {
            true => tr!("Attached").as_str(),
            false => "",
        };
        let state = Label::new(state).size(LabelSize::Small).tone(Tone::Muted);
        ListRow::new(index, notes_index::file_label(&found.note.path).to_owned())
            .icon(IconName::Note)
            .highlights(found.note.marks.clone())
            .end(state)
    }

    fn verb(&self) -> SharedString {
        tr!("Attach or Leave Out").into()
    }

    fn stays_open(&self) -> bool {
        true
    }

    fn choose(&mut self, found: &Choice, _: &mut Window, cx: &mut App) {
        let note = found.note.path.clone();
        self.panel
            .update(cx, |panel, cx| match panel.attached(cx).contains(&note) {
                true => panel.leave_out(&note, cx),
                false => panel.attach(note, cx),
            })
            .ok();
    }
}
