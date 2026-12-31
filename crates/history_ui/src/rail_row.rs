use gpui::{
    AnyElement, App, Div, InteractiveElement, IntoElement, ParentElement, Role, SharedString,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, relative,
};
use row_list::{Row, RowPlace, RowTitle};
use ui::{Label, LabelSize, ThemeContext, Tone, rems_from_px};

const DOT: f32 = 10.;
const DOT_TOP: f32 = 13.;

/// A row beside what it shows, in a list that titles divide.
#[derive(Clone, PartialEq)]
pub enum RailRow<K> {
    Title(SharedString),
    Item {
        key: K,
        name: SharedString,
        /// At the end of the first line.
        time: SharedString,
        detail: SharedString,
        /// Only in a list of moments that follow each other.
        dot: Option<Dot>,
    },
}

/// A moment on the line that joins all of them.
#[derive(Clone, Copy, PartialEq)]
pub struct Dot {
    pub is_now: bool,
    pub is_last: bool,
}

impl Dot {
    fn view(self, is_selected: bool, cx: &App) -> Div {
        let colors = &cx.theme().colors;
        let dot = div().size(rems_from_px(DOT)).rounded_full();
        let dot = match (self.is_now, is_selected) {
            (true, _) => dot.bg(colors.accent),
            (false, true) => dot.border_3().border_color(colors.accent),
            (false, false) => dot.border_2().border_color(colors.border_strong),
        };
        let line = div()
            .absolute()
            .top(rems_from_px(DOT_TOP + DOT + 5.))
            .bottom(rems_from_px(-6.))
            .left(relative(0.5))
            .w(gpui::px(1.))
            .bg(colors.border);
        div()
            .relative()
            .flex_none()
            .h_full()
            .w(rems_from_px(24.))
            .flex()
            .justify_center()
            .pt(rems_from_px(DOT_TOP))
            .child(dot)
            .children((!self.is_last).then_some(line))
    }
}

impl<K: Clone + PartialEq + 'static> Row for RailRow<K> {
    type Key = K;

    fn key(&self) -> Option<K> {
        match self {
            Self::Title(_) => None,
            Self::Item { key, .. } => Some(key.clone()),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, cx: &mut App) -> AnyElement {
        let (name, time, detail, dot) = match self {
            Self::Title(title) => return RowTitle::new(title.clone()).into_any_element(),
            Self::Item {
                name,
                time,
                detail,
                dot,
                ..
            } => (name, time, detail, dot),
        };
        let theme = cx.theme();
        let colors = &theme.colors;
        let quiet = |text: &SharedString| {
            Label::new(text.clone())
                .size(LabelSize::Small)
                .tone(Tone::Secondary)
        };
        let is_selected = place.is_selected;
        let hover = colors.fill_quiet;
        let row = div()
            .id("item")
            .size_full()
            .flex()
            .gap(rems_from_px(10.))
            .px(rems_from_px(if dot.is_some() { 8. } else { 12. }))
            .rounded(theme.metrics.row_radius)
            .border_1()
            .border_color(gpui::transparent_black())
            .role(Role::ListItem)
            .aria_label(format!("{name}, {time} {detail}"))
            .aria_selected(is_selected)
            .map(|row| match is_selected {
                true => row
                    .bg(colors.surface_raised)
                    .border_color(colors.border_subtle),
                false => row.hover(move |row| row.bg(hover)),
            })
            .on_click(move |_, window, cx| place.select(window, cx));
        let first = div()
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .child(div().flex_1().min_w_0().child(Label::new(name.clone())))
            .children((!time.is_empty()).then(|| quiet(time)));
        row.children(dot.map(|dot| dot.view(is_selected, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(first)
                    .children((!detail.is_empty()).then(|| quiet(detail))),
            )
            .into_any_element()
    }
}
