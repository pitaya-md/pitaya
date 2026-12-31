use gpui::{
    AppContext, Context, Div, EntityId, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, Stateful, StatefulInteractiveElement, Styled, Window, div,
};
use ui::{ThemeContext, ThemeFont, rems_from_px};

use crate::{Row, RowList, RowListEvent};

/// A row that the user drags to another place in its list.
#[derive(Clone)]
pub(crate) struct DraggedRow {
    list: EntityId,
    index: usize,
    label: SharedString,
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .max_w(rems_from_px(220.))
            .px(rems_from_px(8.))
            .py(rems_from_px(4.))
            .rounded(theme.metrics.row_radius)
            .bg(theme.colors.fill_selected)
            .text_color(theme.colors.text)
            .text_size(theme.metrics.font_size)
            .theme_font(&theme.fonts.ui)
            .opacity(0.8)
            .child(div().truncate().child(self.label.clone()))
    }
}

impl<R: Row> RowList<R> {
    /// A line shows on which side of the row the dragged one goes.
    pub(crate) fn movable(
        area: Stateful<Div>,
        index: usize,
        label: SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let list = cx.entity_id();
        let dragged = DraggedRow { list, index, label };
        area.on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .can_drop(move |dragged, _, _| {
                let dragged = dragged.downcast_ref::<DraggedRow>();
                dragged.is_some_and(|dragged| dragged.list == list && dragged.index != index)
            })
            .drag_over::<DraggedRow>(move |style, dragged, _, cx| {
                let style = style.border_color(cx.theme().colors.accent);
                match dragged.index < index {
                    true => style.border_b_2(),
                    false => style.border_t_2(),
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedRow, _, cx| {
                this.put(dragged.index, index, cx);
            }))
    }

    pub(crate) fn shift(&mut self, step: isize, cx: &mut Context<Self>) {
        let target = self.selected.and_then(|index| {
            let target = index.checked_add_signed(step)?;
            self.rows
                .get(target)?
                .key()
                .is_some()
                .then_some((index, target))
        });
        if let Some((index, target)) = target.filter(|_| self.is_ordered) {
            self.put(index, target, cx);
        }
    }

    fn put(&mut self, index: usize, target: usize, cx: &mut Context<Self>) {
        let first = self.rows.iter().position(|row| row.key().is_some());
        if let (Some(row), Some(first)) = (self.rows.get(index), first) {
            cx.emit(RowListEvent::Reordered(row.clone(), target - first));
        }
    }
}
