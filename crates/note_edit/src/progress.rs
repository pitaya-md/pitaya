use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::Result;
use gpui::{
    AppContext, AsyncWindowContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    WeakEntity, Window, div, prelude::FluentBuilder,
};
use ui::{Button, ButtonVariant, Cancel, Label, ModalKind, ProgressBar, Spinner, rems_from_px};
use workspace::Workspace;

/// What takes less time shows no dialog.
const PATIENCE: Duration = Duration::from_millis(300);
const TICK: Duration = Duration::from_millis(50);

/// A dialog that shows when a step of a rename takes a while. It has the focus, so nobody types
/// into the notes that are being written.
pub struct Progress {
    view: Entity<ProgressView>,
    _open: Task<()>,
}

struct ProgressView {
    label: &'static str,
    done: Arc<AtomicUsize>,
    /// Unknown while the links are looked for. Only then the user can cancel.
    count: Option<usize>,
    is_cancelled: bool,
    on_cancel: Option<Box<dyn Fn()>>,
    focus: FocusHandle,
    _tick: Task<()>,
}

impl Progress {
    pub fn open(
        label: &'static str,
        workspace: &WeakEntity<Workspace>,
        cx: &mut AsyncWindowContext,
    ) -> Result<Self> {
        let view = cx.new(|cx| ProgressView {
            label,
            done: Arc::default(),
            count: None,
            is_cancelled: false,
            on_cancel: None,
            focus: cx.focus_handle(),
            _tick: Task::ready(()),
        });
        let shown = view.clone();
        let open = workspace.update_in(cx, |_, window, cx| {
            cx.spawn_in(window, async move |workspace, cx| {
                cx.background_executor().timer(PATIENCE).await;
                workspace
                    .update_in(cx, |workspace, window, cx| {
                        shown.update(cx, ProgressView::keep_drawing);
                        workspace.open_modal(ModalKind::Dialog, label, shown, window, cx);
                    })
                    .ok();
            })
        })?;
        Ok(Self { view, _open: open })
    }

    /// From now on it shows how many of `count` steps are done.
    pub fn steps(
        &self,
        count: usize,
        cx: &mut AsyncWindowContext,
    ) -> impl Fn(usize) + Send + Sync + use<> {
        let done = self.view.update(cx, |view, _| {
            view.count = Some(count);
            view.done.clone()
        });
        move |steps| _ = done.fetch_max(steps, Ordering::Relaxed)
    }

    /// Ends the work at once when the user cancels.
    pub fn on_cancel(&self, end: impl Fn() + 'static, cx: &mut AsyncWindowContext) {
        self.view
            .update(cx, |view, _| view.on_cancel = Some(Box::new(end)));
    }

    /// Returns whether the user cancelled.
    pub fn close(self, cx: &mut AsyncWindowContext) -> bool {
        self.view.update(cx, |view, cx| {
            cx.emit(DismissEvent);
            view.is_cancelled
        })
    }
}

impl ProgressView {
    fn keep_drawing(&mut self, cx: &mut Context<Self>) {
        self._tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.count.is_none() {
            self.is_cancelled = true;
            if let Some(end) = &self.on_cancel {
                end();
            }
            cx.emit(DismissEvent);
        }
    }
}

impl EventEmitter<DismissEvent> for ProgressView {}

impl Focusable for ProgressView {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ProgressView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let done = self.done.load(Ordering::Relaxed);
        let label: SharedString = match self.count {
            Some(count) => format!("{} {done} of {count}", self.label).into(),
            None => self.label.into(),
        };
        div()
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Cancel, _, cx| this.cancel(cx)))
            .w(rems_from_px(360.))
            .max_w_full()
            .p(rems_from_px(20.))
            .flex()
            .flex_col()
            .gap(rems_from_px(14.))
            .map(|dialog| match self.count {
                Some(count) => dialog
                    .child(Label::new(label.clone()))
                    .child(ProgressBar::new(
                        "progress",
                        label,
                        done as f32 / count.max(1) as f32,
                    )),
                None => dialog
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(rems_from_px(10.))
                            .child(Spinner::new("spinner", label.clone()))
                            .child(Label::new(label)),
                    )
                    .child(
                        div().flex().justify_end().child(
                            Button::new("cancel", "Cancel")
                                .variant(ButtonVariant::Secondary)
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        ),
                    ),
            })
    }
}
