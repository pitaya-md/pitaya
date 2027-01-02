use std::{path::Path, sync::Arc};

use gpui::{
    App, AppContext, Context, Entity, EntityId, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Subscription,
    Task, Window, div,
};
use language::tr;
use note_text::{Subpath, find_place};
use serde_json::Value;
use ui::{
    Button, ButtonVariant, ControlSize, Label, ThemeContext, Toast, ToastKind, Tone, rems_from_px,
};
use vault::{Saved, VaultPath};

use crate::{
    actions::AddToVault,
    document::{Document, Flushed, OutsideDocument},
    item::{Item, ItemEvent, ItemKind, Location, OpenItem},
    note_view::{NoteView, is_outside_markdown, title},
    session::NotePosition,
};

/// A text file that is in no vault, in a tab that is only for now. Nothing of the vault knows its
/// [`NoteView`], so that nobody takes the file for a note with the same name.
pub(crate) struct OutsideView {
    file: Arc<Path>,
    note: Entity<NoteView>,
    _events: Subscription,
}

impl OutsideView {
    const ID: &'static str = "outside-file";

    pub fn kind() -> ItemKind {
        ItemKind::new(Self::ID, tr!("File"), open).temporary()
    }

    /// `file` has no symbolic links, so that it opens once.
    pub fn location(file: Arc<Path>) -> Location {
        Location {
            outside: Some(file),
            ..Location::new(Self::ID, None, Value::Null)
        }
    }

    fn document(&self, cx: &App) -> Entity<Document> {
        self.note.read(cx).document().clone()
    }

    /// What the file would be as a note of the vault.
    pub fn as_note(this: &Entity<Self>, cx: &App) -> (VaultPath, String) {
        let document = this.read(cx).document(cx);
        let document = document.read(cx);
        let path = document.path();
        let note = is_outside_markdown(path).then(|| {
            let (name, _) = path.split_extension();
            VaultPath::parse(&format!("{name}.md")).ok()
        });
        let text = document.buffer().read(cx).snapshot().to_string();
        (note.flatten().unwrap_or_else(|| path.clone()), text)
    }
}

fn open(
    request: OpenItem,
    window: &mut Window,
    cx: &mut App,
) -> Task<anyhow::Result<Entity<OutsideView>>> {
    let OpenItem {
        location,
        vault,
        workspace,
    } = request;
    let Some(file) = location.outside else {
        return Task::ready(Err(anyhow::anyhow!(tr!("the tab names no file"))));
    };
    let position = NotePosition::from(&location.state);
    let opening = vault.update(cx, |vault, cx| vault.open_outside(file.to_path_buf(), cx));
    window.spawn(cx, async move |cx| {
        let OutsideDocument { document, copies } = opening.await?;
        cx.update(|window, cx| {
            if let Some(workspace) = workspace.upgrade().filter(|_| !copies.is_empty()) {
                let toast = copies_toast(&copies);
                workspace.update(cx, |workspace, cx| workspace.show_toast(toast, cx));
            }
            let note = cx.new(|cx| NoteView::new(document, position, vault, workspace, window, cx));
            cx.new(|cx| OutsideView {
                file,
                _events: cx.subscribe(&note, |_, _, event, cx| cx.emit(*event)),
                note,
            })
        })
    })
}

fn copies_toast(copies: &[Saved]) -> Toast {
    let names = copies.iter().map(|copy| format!("“{}”", title(&copy.path)));
    let names = names.collect::<Vec<_>>().join(", ");
    Toast::new(
        ToastKind::Info,
        tr!("The text that was not saved last time is in {names}"),
    )
    .description(tr!("It is next to the file, which has changed since."))
}

impl EventEmitter<ItemEvent> for OutsideView {}

impl Item for OutsideView {
    fn title(&self, cx: &App) -> SharedString {
        Item::title(self.note.read(cx), cx)
    }

    fn state(&self, cx: &App) -> Value {
        self.note.read(cx).state(cx)
    }

    /// A place as [`note_text`] writes it, without the `#`.
    fn show_subpath(&mut self, subpath: &str, cx: &mut Context<Self>) {
        let subpath = match subpath.strip_prefix('^') {
            Some(block) => Subpath::Block(block.to_owned()),
            None => Subpath::Heading(subpath.to_owned()),
        };
        let text = self.document(cx).read(cx).buffer().read(cx).snapshot();
        let found = cx.background_spawn(async move { find_place(&text.to_string(), &subpath) });
        cx.spawn(async move |this, cx| {
            let Some(range) = found.await else { return };
            this.update(cx, |this, cx| {
                this.note.update(cx, |note, cx| note.show_range(range, cx));
            })
            .ok();
        })
        .detach();
    }

    fn has_problem(&self, cx: &App) -> bool {
        Item::has_problem(self.note.read(cx), cx)
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        self.note.read(cx).is_unsaved(cx)
    }

    fn source(&self, cx: &App) -> Option<EntityId> {
        self.note.read(cx).source(cx)
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        self.note.update(cx, |note, cx| note.flush(cx))
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        self.note.update(cx, |note, cx| note.abandon(cx));
    }

    fn activated(&mut self, cx: &mut Context<Self>) {
        let document = self.document(cx);
        document.update(cx, |document, cx| document.check_file(cx));
    }
}

impl Focusable for OutsideView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.note.focus_handle(cx)
    }
}

impl Render for OutsideView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let folder = self.file.parent().unwrap_or(&self.file);
        let add = Button::new("add-to-vault", tr!("Add to Vault"))
            .variant(ButtonVariant::Outline)
            .size(ControlSize::Mini)
            .action(Box::new(AddToVault));
        let folder = Label::new(folder.display().to_string()).tone(Tone::Secondary);
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .debug_selector(|| "outside-file".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .px(rems_from_px(16.))
                    .py(rems_from_px(6.))
                    .border_b_1()
                    .border_color(cx.theme().colors.border)
                    .child(div().flex_1().min_w_0().child(folder.lines(1)))
                    .child(div().flex_none().child(add)),
            )
            .child(div().flex_1().min_h_0().child(self.note.clone()))
    }
}
