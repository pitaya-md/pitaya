use gpui::{Context, IntoElement, ParentElement, Render, Window, div};
use language::{Text, tr};
use settings_ui::{SettingsRow, SettingsSection};

use crate::{SECTION, STATUS_ROW};

pub(crate) const REASON: Text =
    tr!("This build does not get updates. To change its version, install another one by hand.");

/// The version of a build that no update reaches.
pub(crate) struct Unavailable {
    /// Whether it is a page of its own, whose title says already what this is about.
    pub is_page: bool,
}

impl Render for Unavailable {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let section = match self.is_page {
            true => SettingsSection::untitled(),
            false => SettingsSection::new(SECTION),
        };
        let version = format!("Pitaya {}", env!("CARGO_PKG_VERSION"));
        div().child(section.child(SettingsRow::new(STATUS_ROW, version).description(REASON)))
    }
}
