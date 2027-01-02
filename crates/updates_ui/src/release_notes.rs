use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Task,
    Window, div,
};
use language::tr;
use markdown_ui::ReadingText;
use serde_json::Value;
use ui::{IconName, rems_from_px};
use workspace::{Item, ItemEvent, ItemKind, Location};

use crate::updater::Updater;

const PAGE_WIDTH: f32 = 720.;

/// A tab with what is new in the version that runs. It is no file, and is gone once it closes.
pub(crate) struct ReleaseNotes {
    notes: Entity<ReadingText>,
    focus: FocusHandle,
}

impl ReleaseNotes {
    const ID: &'static str = "release-notes";

    pub fn kind() -> ItemKind {
        let open = |_, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(window, cx))))
        };
        ItemKind::new(Self::ID, tr!("What’s New"), open)
            .icon(IconName::History)
            .temporary()
    }

    pub fn location() -> Location {
        Location::new(Self::ID, None, Value::Null)
    }

    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let updater = Updater::of(cx).read(cx);
        let notes = updater.own_notes().map_or("", |notes| notes);
        let text = {
            let title = tr!(
                "What’s New in Pitaya {version}",
                version = updater.current()
            );
            format!("# {title}\n\n{notes}")
        };
        Self {
            notes: cx.new(|cx| ReadingText::new(text.into(), window, cx)),
            focus: cx.focus_handle(),
        }
    }
}

impl EventEmitter<ItemEvent> for ReleaseNotes {}

impl Focusable for ReleaseNotes {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Item for ReleaseNotes {
    fn title(&self, _: &App) -> SharedString {
        tr!("What’s New").into()
    }
}

impl Render for ReleaseNotes {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page = div()
            .w_full()
            .max_w(rems_from_px(PAGE_WIDTH))
            .px(rems_from_px(16.))
            .py(rems_from_px(20.))
            .child(self.notes.clone());
        div()
            .id("release-notes")
            .debug_selector(|| "release-notes".into())
            .track_focus(&self.focus)
            .size_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .child(page)
    }
}
