use gpui::{App, AppContext as _, Task};

use crate::platform;

/// Whether the system opens Markdown files with this app. `app_id` is the one that the app has in the
/// system.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkdownApp {
    This,
    Other,
    /// Only the user can choose it, in the settings of the system.
    AskSystem,
    /// The system does not know this app, which is not installed or has no bundle.
    Unregistered,
}

impl MarkdownApp {
    pub fn read(app_id: &str, cx: &App) -> Task<Self> {
        let app_id = app_id.to_owned();
        cx.background_spawn(async move { platform::markdown_app(&app_id) })
    }

    /// Has the system open Markdown files with this app, or shows where the user chooses it.
    pub fn choose_this(app_id: &str, cx: &App) -> Task<anyhow::Result<()>> {
        platform::open_markdown_here(app_id, cx)
    }
}
