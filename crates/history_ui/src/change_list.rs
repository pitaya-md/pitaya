use gpui::{
    AnyElement, IntoElement, ListAlignment, ListSizingBehavior, ListState, ParentElement,
    SharedString, Styled, div, list, px,
};
use text_changes::Changes;
use ui::{Label, Tone, rems_from_px};

use crate::change_row::change_row;

/// How much of the changes is drawn outside of the visible part.
const OVERDRAW: f32 = 400.;

/// Shows what differs between two texts. Whoever shows it keeps it, so that it stays scrolled.
pub struct ChangeList {
    changes: Changes,
    state: ListState,
}

impl ChangeList {
    pub fn new(changes: Changes) -> Self {
        let state = ListState::new(changes.rows.len(), ListAlignment::Top, px(OVERDRAW));
        Self { changes, state }
    }

    /// As high as the changes, up to the height of its place. `same` says that there is no difference.
    pub fn view(&self, same: impl Into<SharedString>) -> AnyElement {
        if self.changes.rows.is_empty() {
            return div()
                .p(rems_from_px(18.))
                .child(Label::new(same).tone(Tone::Muted))
                .into_any_element();
        }
        let rows = self.changes.rows.clone();
        let changes = list(self.state.clone(), move |index, _, cx| {
            change_row(&rows[index], cx)
        })
        .with_sizing_behavior(ListSizingBehavior::Infer)
        .min_h_0()
        .py(rems_from_px(8.));
        div()
            .w_full()
            .min_h_0()
            .max_h_full()
            .flex()
            .flex_col()
            .child(changes)
            .into_any_element()
    }
}
