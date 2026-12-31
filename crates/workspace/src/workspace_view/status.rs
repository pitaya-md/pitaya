use std::rc::Rc;

use gpui::{Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div};
use ui::rems_from_px;

use super::Workspace;
use crate::status_bar::{
    OpenStatusItem, StatusItemHandle, StatusItemKind, StatusItemKinds, StatusPlace,
};

pub(super) struct ShownStatusItem {
    kind: Rc<StatusItemKind>,
    pub item: Rc<dyn StatusItemHandle>,
}

impl Workspace {
    /// Makes the status items that came, and lets go of those that went.
    pub(super) fn follow_status_items(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kinds = StatusItemKinds::all(cx).to_vec();
        let mut old = std::mem::take(&mut self.status_items);
        let items = kinds.into_iter().map(|kind| {
            let known = old.iter().position(|shown| Rc::ptr_eq(&shown.kind, &kind));
            if let Some(index) = known {
                return old.swap_remove(index);
            }
            let request = OpenStatusItem {
                vault: self.vault.clone(),
                workspace: cx.weak_entity(),
            };
            let item = kind.open(request, window, cx);
            ShownStatusItem { kind, item }
        });
        self.status_items = items.collect();
        self.tell_active(window, cx);
        cx.notify();
    }

    pub(super) fn render_status_bar(&self) -> Option<impl IntoElement + use<>> {
        let is_shown =
            |shown: &&ShownStatusItem| !self.is_writing || shown.kind.shows_while_writing();
        let mut items = self.status_items.iter().filter(is_shown);
        items.next()?;
        let at = |place| {
            let items = self.status_items.iter().filter(is_shown);
            let items = items.filter(move |shown| shown.kind.place() == place);
            let views: Vec<_> = items.map(|shown| shown.item.view()).collect();
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(12.))
                .children(views)
        };
        Some(
            div()
                .debug_selector(|| "status-bar".into())
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap(rems_from_px(12.))
                .pt(rems_from_px(2.))
                .pb(rems_from_px(6.))
                .px(rems_from_px(14.))
                .child(at(StatusPlace::Start))
                .child(
                    // What comes and goes is away from the corner, where it leaves no hole.
                    at(StatusPlace::End)
                        .min_w_0()
                        .flex_row_reverse()
                        .overflow_hidden(),
                ),
        )
    }
}
