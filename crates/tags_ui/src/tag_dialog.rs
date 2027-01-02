use gpui::{
    App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, WeakEntity, Window,
    div,
};
use language::tr;
use live_index::LiveIndex;
use ui::{
    Button, ButtonVariant, Label, LabelSize, ModalKind, TextField, TextFieldEvent, Tone,
    rems_from_px,
};
use workspace::Workspace;

use crate::{rename_tag::rename_tag, tag_edit::TagName};

const WIDTH: f32 = 380.;

/// Asks for the new name of a tag.
pub struct RenameTagDialog {
    /// In lower case.
    tag: SharedString,
    name: Entity<TextField>,
    index: Entity<LiveIndex>,
    workspace: WeakEntity<Workspace>,
    _name_events: Subscription,
}

impl RenameTagDialog {
    pub fn open(
        tag: SharedString,
        workspace: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let index = LiveIndex::of(workspace.vault(), cx);
        let handle = cx.weak_entity();
        let dialog = cx.new(|cx| Self::new(tag, index, handle, window, cx));
        workspace.open_modal(ModalKind::Dialog, tr!("Rename Tag"), dialog, window, cx);
    }

    fn new(
        tag: SharedString,
        index: Entity<LiveIndex>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            let mut name = TextField::new(tr!("Name"), window, cx);
            name.set_text(&tag, cx);
            name.select(0..tag.len(), cx);
            name
        });
        Self {
            _name_events: cx.subscribe_in(
                &name,
                window,
                |this, _, event, window, cx| match event {
                    TextFieldEvent::Submitted => this.submit(window, cx),
                    TextFieldEvent::Changed => cx.notify(),
                    TextFieldEvent::Cancelled | TextFieldEvent::Blurred => {}
                },
            ),
            tag,
            name,
            index,
            workspace,
        }
    }

    /// The name, and what the user should know before the rename.
    fn check(&self, cx: &App) -> (Option<TagName>, String) {
        let name = match TagName::parse(&self.name.read(cx).text(cx)) {
            Ok(name) => name,
            Err(error) => return (None, error.to_string()),
        };
        let key = name.key();
        let notes = self.index.read(cx).snapshot();
        let others = notes.map_or(0, |notes| notes.notes_with_tag(&key).len());
        let is_other = key != *self.tag && !key.starts_with(&format!("{}/", self.tag));
        let text = match is_other && others > 0 {
            true => tr!(
                others,
                one: "{others} note already has {name}. The two tags become one.",
                other: "{others} notes already have {name}. The two tags become one."
            ),
            false => tr!(
                "Changes #{tag} and the tags below it in every note.",
                tag = self.tag
            ),
        };
        (Some(name), text)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(name), _) = self.check(cx) else {
            return;
        };
        cx.emit(DismissEvent);
        let (tag, workspace) = (self.tag.to_string(), self.workspace.clone());
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |_, cx| rename_tag(tag, name, window, cx))
                .ok();
        });
    }
}

impl EventEmitter<DismissEvent> for RenameTagDialog {}

impl Focusable for RenameTagDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

impl Render for RenameTagDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (name, text) = self.check(cx);
        let cancel = Button::new("cancel", tr!("Cancel"))
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent)));
        let rename = Button::new("rename", tr!("Rename"))
            .disabled(name.is_none())
            .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx)));
        div()
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .child(Label::new(tr!("Rename #{tag}", tag = self.tag)).size(LabelSize::Large))
            .child(self.name.clone())
            .child(Label::new(text).size(LabelSize::Small).tone(Tone::Muted))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(rems_from_px(8.))
                    .child(cancel)
                    .child(rename),
            )
    }
}
