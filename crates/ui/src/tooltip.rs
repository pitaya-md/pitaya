use gpui::{
    Action, AnyView, App, AppContext, Context, IntoElement, ParentElement, Render, SharedString,
    Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::{KeybindingHint, ThemeContext, ThemeFont, rems_from_px};

/// A short text that names what is under the mouse.
pub struct Tooltip {
    text: SharedString,
    action: Option<Box<dyn Action>>,
}

impl Tooltip {
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            action: None,
        }
    }

    /// Also shows the keys that run `action`.
    pub fn action(mut self, action: Box<dyn Action>) -> Self {
        self.action = Some(action);
        self
    }

    /// What [`tooltip`](gpui::StatefulInteractiveElement::tooltip) of any element takes.
    pub fn build(self) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
        move |window, cx| {
            let action = self.action.as_deref();
            let view = TooltipView {
                text: self.text.clone(),
                hint: action.and_then(|action| KeybindingHint::for_action(action, window, cx)),
            };
            cx.new(|_| view).into()
        }
    }
}

struct TooltipView {
    text: SharedString,
    hint: Option<KeybindingHint>,
}

/// Room for the pointer, which GPUI puts at the corner of the tooltip.
const POINTER_GAP: gpui::Rems = rems_from_px(12.0);

impl Render for TooltipView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = &theme.colors;
        div().pt(POINTER_GAP).pl(rems_from_px(4.0)).child(
            div()
                .flex()
                .items_center()
                .gap(rems_from_px(8.0))
                .max_w(rems_from_px(320.0))
                .px(rems_from_px(9.0))
                .py(rems_from_px(5.0))
                .rounded(theme.metrics.row_radius)
                .bg(colors.tooltip)
                .shadow(theme.elevations.menu.clone())
                .theme_font(&theme.fonts.ui)
                .font_weight(theme.fonts.ui_weight)
                .text_size(theme.metrics.font_size - px(1.0))
                .text_color(colors.tooltip_text)
                .child(div().min_w_0().child(self.text.clone()))
                .when_some(self.hint.clone(), |tooltip, hint| {
                    tooltip.child(
                        div()
                            .text_color(colors.tooltip_text.opacity(0.7))
                            .child(hint.keys().clone()),
                    )
                }),
        )
    }
}
