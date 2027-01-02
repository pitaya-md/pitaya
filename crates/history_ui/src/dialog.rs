use std::rc::Rc;

use gpui::{
    AnyElement, App, Div, FontWeight, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, div, relative,
};
use language::{Text, tr};
use ui::{Button, IconName, Label, LabelSize, ThemeContext, Tone, dialog_radius, rems_from_px};

const WIDTH: f32 = 1080.;
const HEIGHT: f32 = 720.;
const RAIL_WIDTH: f32 = 320.;

/// How much of the window a dialog takes at most.
const MOST_OF_WINDOW: f32 = 0.85;

type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// A dialog with a list on its left, and on its right what is in the selected row.
pub struct ListDialog {
    pub title: Text,
    pub detail: Option<SharedString>,
    pub rail: Div,
    pub page: Option<Page>,
    pub on_close: Close,
}

/// What is in the selected row.
pub struct Page {
    pub title: SharedString,
    pub about: SharedString,
    /// Beside the title.
    pub choice: Option<AnyElement>,
    pub content: AnyElement,
    pub footer: Div,
}

impl ListDialog {
    pub fn view(self, window: &Window, cx: &App) -> Div {
        let theme = cx.theme();
        let line = theme.colors.border_subtle;
        let highest = window.viewport_size().height * MOST_OF_WINDOW;
        let height = rems_from_px(HEIGHT).to_pixels(window.rem_size());
        let on_close = self.on_close;
        let close = Button::icon_only("close", IconName::Close, tr!("Close"))
            .on_click(move |_, window, cx| on_close(window, cx));
        let title = div()
            .flex_1()
            .min_w_0()
            .child(Label::new(self.title).weight(FontWeight::SEMIBOLD))
            .children(self.detail.map(small));
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(12.))
            .min_h(rems_from_px(56.))
            .pl(rems_from_px(20.))
            .pr(rems_from_px(12.))
            .py(rems_from_px(10.))
            .border_b_1()
            .border_color(line)
            .child(title)
            .child(close);
        let page = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(head)
            .children(self.page.map(|page| page.view(line)));
        div()
            .w(rems_from_px(WIDTH))
            .max_w_full()
            .h(height.min(highest))
            .flex()
            .child(
                self.rail
                    .flex_none()
                    .w(rems_from_px(RAIL_WIDTH))
                    .max_w(relative(0.4))
                    .h_full()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .rounded_l(dialog_radius(theme))
                    .bg(theme.colors.sidebar)
                    .border_r_1()
                    .border_color(line),
            )
            .child(page)
    }
}

impl Page {
    fn view(self, line: gpui::Hsla) -> Div {
        let head = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_x(rems_from_px(12.))
            .gap_y(rems_from_px(10.))
            .px(rems_from_px(20.))
            .pt(rems_from_px(16.))
            .pb(rems_from_px(14.))
            .child(
                div()
                    .flex_1()
                    .min_w(rems_from_px(160.))
                    .child(Label::new(self.title).weight(FontWeight::SEMIBOLD))
                    .child(small(self.about)),
            )
            .children(self.choice);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(head)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .px(rems_from_px(20.))
                    .pb(rems_from_px(20.))
                    .child(self.content),
            )
            .child(
                self.footer
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap(rems_from_px(8.))
                    .px(rems_from_px(20.))
                    .py(rems_from_px(12.))
                    .border_t_1()
                    .border_color(line),
            )
    }
}

fn small(text: SharedString) -> Label {
    Label::new(text)
        .size(LabelSize::Small)
        .tone(Tone::Secondary)
}

/// What the page shows lies on this.
pub fn sheet(cx: &App) -> Div {
    div()
        .rounded(rems_from_px(12.))
        .bg(cx.theme().colors.background_secondary)
}

/// A line of text in place of the content.
pub fn message(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    sheet(cx)
        .px(rems_from_px(24.))
        .py(rems_from_px(20.))
        .text_color(cx.theme().colors.text_secondary)
        .child(text.into())
        .into_any_element()
}

/// The names of what is in a folder.
pub(crate) fn names(names: &[String], cx: &App) -> AnyElement {
    let names = names.iter().map(|name| Label::new(name.clone()));
    sheet(cx)
        .id("content")
        .debug_selector(|| "deleted.files".into())
        .max_h_full()
        .overflow_y_scroll()
        .px(rems_from_px(24.))
        .py(rems_from_px(20.))
        .children(names)
        .into_any_element()
}
