use gpui::{App, AppContext, Context, Entity, SharedString, Task, WeakEntity, Window};
use language::tr;
use live_index::LiveIndex;
use markdown::{Document, PatchError};
use note_edit::edit_note;
use ui::{IconName, Label, LabelSize, ListRow, ModalKind, Toast, ToastKind, Tone};
use workspace::{Picker, PickerDelegate, Workspace};

use crate::{
    rename_tag::count,
    tag_edit::{TagName, is_listed, set_listed},
};

/// Adds tags to the open note and takes them away.
pub struct TagPicker {
    note: Entity<workspace::Document>,
    index: Entity<LiveIndex>,
    workspace: WeakEntity<Workspace>,
    /// Why the text of the field cannot be a new tag.
    problem: Option<SharedString>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundTag {
    pub tag: TagName,
    pub state: TagState,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TagState {
    /// No note has it yet.
    New,
    /// So many notes have it, and this one does not.
    Used(usize),
    /// The properties of the note list it.
    Added,
    /// Only the text of the note has it.
    InText,
}

impl TagPicker {
    pub fn open(workspace: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
        let Some(note) = workspace.pane().read(cx).shown_note(cx) else {
            return;
        };
        let note = note.read(cx).document().clone();
        let text = note.read(cx).buffer().clone();
        let picker = Self {
            note,
            index: LiveIndex::of(workspace.vault(), cx),
            workspace: cx.weak_entity(),
            problem: None,
        };
        let picker = cx.new(|cx| {
            cx.observe_in(&text, window, |picker: &mut Picker<Self>, _, window, cx| {
                picker.refresh(window, cx);
            })
            .detach();
            Picker::new(picker, window, cx)
        });
        workspace.open_modal(ModalKind::Command, tr!("Tag Picker"), picker, window, cx);
    }
}

fn find(tags: Vec<(TagName, usize)>, source: &str, query: &str) -> Vec<FoundTag> {
    let written = Document::parse(source).map(|document| document.tag_names(source));
    let written = written.unwrap_or_default();
    let state = |tag: &TagName, count| match written.contains(&tag.key()) {
        true if is_listed(source, tag) => TagState::Added,
        true => TagState::InText,
        false => TagState::Used(count),
    };
    let key = query.trim().trim_start_matches('#').to_lowercase();
    let found = tags.into_iter().filter(|(tag, _)| tag.key().contains(&key));
    let mut found: Vec<_> = found
        .map(|(tag, count)| FoundTag {
            state: state(&tag, count),
            tag,
        })
        .collect();
    found.sort_by_key(|found| found.tag.key() != key);
    if let Ok(tag) = TagName::parse(query)
        && found.iter().all(|found| found.tag.key() != key)
    {
        let state = TagState::New;
        found.push(FoundTag { tag, state });
    }
    found
}

impl PickerDelegate for TagPicker {
    type Match = FoundTag;

    fn placeholder(&self) -> SharedString {
        tr!("Add or remove a tag").into()
    }

    fn empty_text(&self, query: &str, _: &App) -> SharedString {
        match query.trim() {
            "" => tr!("No note has a tag yet. Type a name to make the first one").into(),
            _ => self.problem.clone().unwrap_or_default(),
        }
    }

    fn search(&mut self, query: String, cx: &mut Context<Picker<Self>>) -> Task<Vec<FoundTag>> {
        let problem = TagName::parse(&query).err();
        self.problem = problem.map(|problem| problem.to_string().into());
        let notes = self.index.read(cx).snapshot().cloned();
        let source = self.note.read(cx).buffer().read(cx).snapshot();
        cx.background_spawn(async move {
            let tags = notes.iter().flat_map(|notes| notes.tags());
            let tags = tags.filter_map(|(tag, count)| Some((TagName::parse(tag).ok()?, count)));
            find(tags.collect(), &source.to_string(), &query)
        })
    }

    fn row(&self, index: usize, found: &FoundTag) -> ListRow {
        let (icon, label) = match found.state {
            TagState::New => (IconName::Plus, tr!("Create {tag}", tag = found.tag)),
            _ => (IconName::Tag, found.tag.as_str().to_owned()),
        };
        let end = match found.state {
            TagState::New => String::new(),
            TagState::Used(notes) => count(notes),
            TagState::Added => tr!("Added").to_string(),
            TagState::InText => tr!("In the text").to_string(),
        };
        let end = Label::new(end).size(LabelSize::Small).tone(Tone::Muted);
        ListRow::new(index, label).icon(icon).end(end)
    }

    fn stays_open(&self) -> bool {
        true
    }

    fn choose(&mut self, found: &FoundTag, _: &mut Window, cx: &mut App) {
        let (tag, state) = (found.tag.clone(), found.state);
        let note = self.note.read(cx).path().clone();
        self.workspace
            .update(cx, |workspace, cx| match state {
                TagState::InText => {
                    let title = tr!("{tag} is in the text of the note");
                    let toast = Toast::new(ToastKind::Info, title);
                    workspace.show_toast(toast.description(tr!("Remove it there.")), cx);
                }
                TagState::New | TagState::Used(_) => set_tag(note, tag, true, workspace, cx),
                TagState::Added => set_tag(note, tag, false, workspace, cx),
            })
            .ok();
    }
}

fn set_tag(
    note: vault::VaultPath,
    tag: TagName,
    is_on: bool,
    workspace: &Workspace,
    cx: &mut Context<Workspace>,
) {
    let vault = workspace.vault().clone();
    cx.spawn(async move |workspace, cx| {
        let plan = move |text: &str| Ok::<_, PatchError>((set_listed(text, &tag, is_on)?, ()));
        if let Err(error) = edit_note(&vault, &note, plan, cx).await {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.report(tr!("The tags were not changed").as_str(), &error, cx);
                })
                .ok();
        }
    })
    .detach();
}
