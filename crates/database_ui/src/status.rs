use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Subscription, Window, div,
};
use ui::Label;
use workspace::{ActiveItem, StatusItem, StatusItemKind, StatusPlace};

use crate::page::{DatabasePage, shown_count};

/// How many notes the page of a database shows, in the status bar.
pub(crate) struct ShownNotes {
    page: Option<(Entity<DatabasePage>, Subscription)>,
}

impl ShownNotes {
    const ID: &'static str = "database-notes";

    pub fn kind() -> StatusItemKind {
        StatusItemKind::new(Self::ID, StatusPlace::Start, |_, _, cx: &mut App| {
            cx.new(|_| Self { page: None })
        })
    }
}

impl StatusItem for ShownNotes {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = active.and_then(|active| active.item.as_ref());
        let page = item.and_then(|item| item.downcast::<DatabasePage>());
        self.page = page.map(|page| {
            let changes = cx.observe(&page, |_, _, cx| cx.notify());
            (page, changes)
        });
        cx.notify();
    }
}

impl Render for ShownNotes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = self.page.as_ref().map(|(page, _)| page.read(cx));
        let ready = page.and_then(|page| page.ready(cx));
        div().children(ready.map(|ready| Label::status_item(shown_count(ready))))
    }
}
