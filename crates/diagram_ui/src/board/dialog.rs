use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, WeakEntity, Window,
    div, px,
};
use language::tr;
use ui::{Button, IconName, Label, ThemeContext, Tooltip};
use workspace::{Item, Workspace};

use super::{DrawingBoard, LinkFollowed, open_board};

/// The board in a window over the note.
pub(crate) struct DrawingDialog {
    board: Entity<DrawingBoard>,
    workspace: WeakEntity<Workspace>,
}

impl EventEmitter<DismissEvent> for DrawingDialog {}

impl Focusable for DrawingDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.board.focus_handle(cx)
    }
}

impl DrawingDialog {
    pub fn new(
        board: Entity<DrawingBoard>,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        board.update(cx, |board, _| board.is_in_dialog = true);
        cx.observe(&board, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&board, |_, _, _: &LinkFollowed, cx| cx.emit(DismissEvent))
            .detach();
        Self { board, workspace }
    }

    fn open_in_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.board.update(cx, |board, cx| {
            board.finish_writing(cx);
            board.finish_linking(cx);
            board.finish_naming(cx);
        });
        let board = self.board.read(cx);
        let path = board.document.read(cx).path().clone();
        let Some(copy) = board.copy.clone() else {
            return;
        };
        cx.emit(DismissEvent);
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    open_board(workspace, path, &copy, window, cx);
                })
                .ok();
        });
    }
}

impl Render for DrawingDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let size = window.viewport_size();
        let title = self.board.read(cx).title(cx);
        div()
            .flex()
            .flex_col()
            .w(size.width * 0.9)
            .h(size.height * 0.85)
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(4.))
                    .px(px(12.))
                    .py(px(6.))
                    .border_b_1()
                    .border_color(cx.theme().colors.border_subtle)
                    .child(
                        div()
                            .id("drawing-title")
                            .debug_selector(|| "drawing-title".into())
                            .min_w_0()
                            .tooltip(Tooltip::new(tr!("Rename Drawing")).build())
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.board
                                    .update(cx, |board, cx| board.edit_title(window, cx));
                            }))
                            .child(Label::new(title)),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::icon_only(
                            "drawing-tab",
                            IconName::ExternalLink,
                            tr!("Open in Tab"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_in_tab(window, cx);
                        })),
                    )
                    .child(
                        Button::icon_only("drawing-close", IconName::Close, tr!("Close"))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                    ),
            )
            .child(div().flex_1().min_h_0().child(self.board.clone()))
    }
}
