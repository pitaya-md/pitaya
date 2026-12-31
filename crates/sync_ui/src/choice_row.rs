use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use ui::{Checkbox, Label, LabelSize, ThemeContext, Tone, rems_from_px};

type ToggleHandler = Rc<dyn Fn(&mut Window, &mut App)>;

/// Someone or something in a list that a press chooses.
#[derive(IntoElement)]
pub struct ChoiceRow {
    id: SharedString,
    label: SharedString,
    detail: Option<SharedString>,
    picture: AnyElement,
    is_chosen: bool,
    /// Whether the person cannot change it.
    is_locked: bool,
    end: Option<AnyElement>,
    on_toggle: ToggleHandler,
}

pub(crate) fn row_height(cx: &App) -> Pixels {
    cx.theme().metrics.scaled(px(42.))
}

impl ChoiceRow {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        picture: impl IntoElement,
        is_chosen: bool,
        on_toggle: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: None,
            picture: picture.into_any_element(),
            is_chosen,
            is_locked: false,
            end: None,
            on_toggle: Rc::new(on_toggle),
        }
    }

    pub fn detail(mut self, detail: Option<impl Into<SharedString>>) -> Self {
        self.detail = detail.map(Into::into);
        self
    }

    pub fn locked(mut self, is_locked: bool) -> Self {
        self.is_locked = is_locked;
        self
    }

    /// What stands at the end of the row and does not choose it.
    pub fn end(mut self, end: Option<impl IntoElement>) -> Self {
        self.end = end.map(IntoElement::into_any_element);
        self
    }
}

impl RenderOnce for ChoiceRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            label,
            detail,
            picture,
            is_chosen,
            is_locked,
            end,
            on_toggle,
        } = self;
        let hover = cx.theme().colors.fill_quiet;
        let toggle = on_toggle.clone();
        let checkbox = Checkbox::new(format!("{id}-in"), label.clone(), is_chosen)
            .hide_label()
            .disabled(is_locked)
            .on_toggle(move |_, window, cx| {
                cx.stop_propagation();
                toggle(window, cx);
            });
        let detail =
            detail.map(|detail| Label::new(detail).size(LabelSize::Small).tone(Tone::Muted));
        let texts = div().flex_1().min_w_0().child(Label::new(label));
        let start = div()
            .id(format!("{id}-row"))
            .debug_selector(|| id.to_string())
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap(rems_from_px(10.))
            .when(!is_locked, |start| {
                start.on_click(move |_, window, cx| on_toggle(window, cx))
            })
            .child(checkbox)
            .child(picture)
            .child(texts.children(detail));
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .h(row_height(cx))
            .px(rems_from_px(10.))
            .when(!is_locked, |row| row.hover(move |row| row.bg(hover)))
            .child(start)
            .children(end)
    }
}
