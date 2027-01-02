use gpui::{App, Task};

use crate::MarkdownApp;

/// Windows lets no app make itself the default.
pub(crate) fn markdown_app(_: &str) -> MarkdownApp {
    MarkdownApp::AskSystem
}

/// The installer registers the app by its id.
pub(crate) fn open_markdown_here(app_id: &str, cx: &App) -> Task<anyhow::Result<()>> {
    cx.open_url(&format!(
        "ms-settings:defaultapps?registeredAppUser={app_id}"
    ));
    Task::ready(Ok(()))
}
