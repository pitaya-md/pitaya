use gpui::{
    App, FontWeight, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString,
    Styled, Window, div, prelude::FluentBuilder, px,
};
use ui::{Card, Label, ThemeContext, Tone, rems_from_px};

type ChooseHandler = Box<dyn Fn(&mut Window, &mut App)>;

/// One of a few answers to a question, with what it means below its name.
#[derive(IntoElement)]
pub struct ChoiceCard {
    id: SharedString,
    title: SharedString,
    description: SharedString,
    is_chosen: bool,
    is_disabled: bool,
    on_choose: Option<ChooseHandler>,
}

impl ChoiceCard {
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        is_chosen: bool,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            description: description.into(),
            is_chosen,
            is_disabled: false,
            on_choose: None,
        }
    }

    /// For a choice that shows only to say why it cannot be made.
    pub fn disabled(mut self) -> Self {
        self.is_disabled = true;
        self
    }

    pub fn on_choose(mut self, choose: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_choose = Some(Box::new(choose));
        self
    }
}

impl RenderOnce for ChoiceCard {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = &cx.theme().colors;
        let (ring, fill) = match self.is_chosen {
            true => (colors.accent, colors.accent),
            false => (colors.border_strong, colors.background_elevated),
        };
        let mark = div()
            .flex_none()
            .size(rems_from_px(16.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_1()
            .border_color(ring)
            .bg(fill)
            .children(self.is_chosen.then(|| {
                div()
                    .size(rems_from_px(6.))
                    .rounded_full()
                    .bg(colors.background_elevated)
            }));
        let words = div()
            .flex_1()
            .min_w_0()
            .child(Label::new(self.title.clone()).weight(FontWeight::MEDIUM))
            .child(
                div()
                    .text_size(cx.theme().metrics.font_size - px(1.))
                    .text_color(Tone::Secondary.color(cx.theme()))
                    .child(self.description),
            );
        let selector = self.id.clone();
        let card = Card::new(self.id, self.title).selected(self.is_chosen);
        let card = match self.on_choose {
            Some(choose) => card.on_click(move |_, window, cx| choose(window, cx)),
            None => card,
        };
        let card = card.child(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(12.))
                .px(rems_from_px(14.))
                .py(rems_from_px(10.))
                .child(mark)
                .child(words),
        );
        div()
            .w_full()
            .debug_selector(move || selector.to_string())
            .when(self.is_disabled, |choice| choice.opacity(0.5))
            .child(card)
    }
}
