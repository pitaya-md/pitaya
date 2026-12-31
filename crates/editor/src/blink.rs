use crate::view::Editor;
use gpui::{Context, Task};
use std::time::Duration;

const INTERVAL: Duration = Duration::from_millis(500);

/// Whether carets are in the visible half of their blink.
#[derive(Default)]
pub(crate) struct Blink {
    is_visible: bool,
    task: Option<Task<()>>,
}

impl Blink {
    pub fn is_visible(&self) -> bool {
        self.is_visible
    }

    /// Whether the editor has the keyboard focus.
    pub fn is_running(&self) -> bool {
        self.task.is_some()
    }

    /// Shows the caret and starts a new cycle.
    pub fn restart(&mut self, cx: &Context<Editor>) {
        self.is_visible = true;
        self.task = Some(cx.spawn(async move |editor, cx| {
            loop {
                cx.background_executor().timer(INTERVAL).await;
                let updated = editor.update(cx, |editor, cx| {
                    editor.blink.toggle();
                    cx.notify();
                });
                if updated.is_err() {
                    break;
                }
            }
        }));
    }

    pub fn stop(&mut self) {
        self.is_visible = false;
        self.task = None;
    }

    pub fn toggle(&mut self) {
        self.is_visible = !self.is_visible;
    }
}
