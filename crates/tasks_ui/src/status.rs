use gpui::{
    App, AppContext, Context, Entity, IntoElement, ParentElement, Render, Subscription, Window, div,
};
use language::tr;
use ui::Label;
use workspace::{ActiveItem, StatusItem, StatusItemKind, StatusPlace};

use crate::tasks_page::TasksPage;

/// How many tasks are due, in the status bar of the page with the tasks.
pub(crate) struct DueToday {
    page: Option<(Entity<TasksPage>, Subscription)>,
}

impl DueToday {
    const ID: &'static str = "tasks-due";

    pub fn kind() -> StatusItemKind {
        StatusItemKind::new(Self::ID, StatusPlace::Start, |_, _, cx: &mut App| {
            cx.new(|_| Self { page: None })
        })
    }
}

impl StatusItem for DueToday {
    fn active_item_changed(
        &mut self,
        active: Option<&ActiveItem>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let item = active.and_then(|active| active.item.as_ref());
        let page = item.and_then(|item| item.downcast::<TasksPage>());
        self.page = page.map(|page| {
            let changes = cx.observe(&page, |_, _, cx| cx.notify());
            (page, changes)
        });
        cx.notify();
    }
}

impl Render for DueToday {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let due = self.page.as_ref().map(|(page, _)| page.read(cx).due(cx));
        div().children(due.map(|due| Label::status_item(tr!("{due} due today"))))
    }
}
