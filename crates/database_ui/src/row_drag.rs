use gpui::{Context, IntoElement, ParentElement, Render, SharedString, Styled, Window, div};
use properties::database::GroupKey;
use ui::{Icon, IconName, IconSize, ThemeContext, ThemeFont, rems_from_px};
use vault::VaultPath;

/// A row under the mouse, on its way to another place.
#[derive(Clone)]
pub struct DraggedRow {
    pub path: VaultPath,
    pub title: SharedString,
    /// The group that it leaves.
    pub group: Option<GroupKey>,
}

impl DraggedRow {
    pub fn new(path: &VaultPath, group: Option<GroupKey>) -> Self {
        Self {
            path: path.clone(),
            title: live_index::title(path).to_owned().into(),
            group,
        }
    }
}

impl Render for DraggedRow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .max_w(rems_from_px(260.))
            .px(rems_from_px(10.))
            .py(rems_from_px(6.))
            .rounded(rems_from_px(8.))
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.surface_raised)
            .text_color(theme.colors.text)
            .text_size(theme.metrics.font_size)
            .theme_font(&theme.fonts.ui)
            .child(Icon::new(IconName::FileText).size(IconSize::XSmall))
            .child(div().min_w_0().truncate().child(self.title.clone()))
    }
}
