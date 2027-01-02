use gpui::{
    App, Context, DismissEvent, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Task, WeakEntity,
    Window, div,
};
use language::{Text, tr};
use ui::{Button, ButtonVariant, ControlSize, Label, LabelSize, ThemeContext, Tone, rems_from_px};
use vault::{RecoveredId, RecoveredItem};

use crate::workspace_view::Workspace;

const PREVIEW_CHARS: usize = 160;

/// Lists the texts that could not go into their note, to bring each back as a note of its own.
pub(crate) struct RecoveredTexts {
    texts: Vec<RecoveredText>,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
}

pub(crate) struct RecoveredText {
    pub item: RecoveredItem,
    pub preview: String,
}

impl RecoveredText {
    pub fn new(item: RecoveredItem, bytes: &[u8]) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        Self {
            item,
            preview: words.chars().take(PREVIEW_CHARS).collect(),
        }
    }
}

impl RecoveredTexts {
    pub fn new(
        texts: Vec<RecoveredText>,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            texts,
            workspace,
            focus: cx.focus_handle(),
        }
    }

    /// Runs an action that says whether the text left the list.
    fn act(
        &self,
        id: &RecoveredId,
        action: impl FnOnce(
            &mut Workspace,
            RecoveredItem,
            &mut Window,
            &mut Context<Workspace>,
        ) -> Task<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self.texts.iter().find(|text| text.item.id == *id) else {
            return;
        };
        let item = text.item.clone();
        let gone = self
            .workspace
            .update(cx, |workspace, cx| action(workspace, item, window, cx))
            .unwrap_or_else(|_| Task::ready(false));
        let id = id.clone();
        cx.spawn(async move |this, cx| {
            if !gone.await {
                return;
            }
            this.update(cx, |this, cx| {
                this.texts.retain(|text| text.item.id != id);
                if this.texts.is_empty() {
                    cx.emit(DismissEvent);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// For text that no note may take, because this person can only view the vault.
    fn copy(&self, id: &RecoveredId, cx: &mut Context<Self>) {
        self.workspace
            .update(cx, |workspace, cx| workspace.copy_recovered(id.clone(), cx))
            .ok();
    }

    fn row(&self, index: usize, text: &RecoveredText, cx: &Context<Self>) -> impl IntoElement {
        let id = text.item.id.clone();
        let (other, copied) = (id.clone(), id.clone());
        let name = text
            .item
            .name
            .as_deref()
            .unwrap_or(tr!("Left by a crash").as_str());
        let button = |id: &'static str, label: Text| {
            Button::new((id, index), label)
                .variant(ButtonVariant::Outline)
                .size(ControlSize::Mini)
        };
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(Label::new(name.to_owned()))
                    .child(
                        Label::new(text.preview.clone())
                            .size(LabelSize::Small)
                            .tone(Tone::Muted),
                    ),
            )
            .child(
                button("copy", tr!("Copy")).on_click(cx.listener(move |this, _, _, cx| {
                    this.copy(&copied, cx);
                })),
            )
            .child(div().debug_selector(|| format!("restore-{index}")).child(
                button("restore", tr!("Restore as Note")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.act(&id, Workspace::restore_recovered, window, cx);
                    },
                )),
            ))
            .child(div().debug_selector(|| format!("delete-{index}")).child(
                button("delete", tr!("Delete…")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.act(&other, Workspace::discard_recovered, window, cx);
                    },
                )),
            ))
    }
}

impl EventEmitter<DismissEvent> for RecoveredTexts {}

impl Focusable for RecoveredTexts {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for RecoveredTexts {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = self.texts.iter().enumerate();
        let rows: Vec<_> = rows
            .map(|(index, text)| self.row(index, text, cx).into_any_element())
            .collect();
        let text = if rows.is_empty() {
            tr!("Every text is in its note.")
        } else {
            tr!("These texts could not go into their notes. Nothing here is deleted by itself.")
        };
        div()
            .track_focus(&self.focus)
            .w(rems_from_px(520.))
            .max_w_full()
            .p(rems_from_px(18.))
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .child(Label::new(tr!("Recovered Texts")).size(LabelSize::Large))
            .child(
                div()
                    .text_color(cx.theme().colors.text_secondary)
                    .child(text.as_str()),
            )
            .child(
                div()
                    .id("texts")
                    .max_h(rems_from_px(320.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(10.))
                    .children(rows),
            )
            .child(
                div().flex().justify_end().child(
                    Button::new("done", tr!("Done"))
                        .variant(ButtonVariant::Secondary)
                        .size(ControlSize::Small)
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                ),
            )
    }
}
