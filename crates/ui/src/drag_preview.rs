use gpui::{Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div};

use crate::{Icon, ThemeContext, ThemeFont, rems_from_px};

/// What follows the pointer while the user drags a row or a tab.
#[derive(Clone)]
pub(crate) struct DragPreview {
    pub(crate) label: SharedString,
    pub(crate) icon: Option<Icon>,
}

impl Render for DragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(6.0))
            .max_w(rems_from_px(220.0))
            .h(theme.metrics.row_height)
            .px(rems_from_px(8.0))
            .rounded(theme.metrics.row_radius)
            .bg(theme.colors.fill_selected)
            .text_color(theme.colors.text)
            .text_size(theme.metrics.font_size)
            .theme_font(&theme.fonts.ui)
            .opacity(0.8)
            .children(self.icon.clone().map(|icon| icon.size(rems_from_px(15.0))))
            .child(div().min_w_0().truncate().child(self.label.clone()))
    }
}
