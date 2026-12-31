use gpui::{
    App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, PromptButton, PromptHandle, PromptLevel, PromptResponse, Render,
    RenderablePromptHandle, Role, SharedString, StatefulInteractiveElement, Styled, Window, black,
    div, prelude::FluentBuilder, relative,
};
use theme::Hook;

use crate::active_theme::StylesContext;
use crate::modal::keep_focus;
use crate::{
    ActiveTheme, Button, ButtonVariant, Cancel, Confirm, ControlStyle, FocusNext, FocusPrevious,
    ThemeContext, ThemeFont, actions, modal, rems_from_px,
};

pub(crate) struct Styles(ControlStyle);

impl Styles {
    pub(crate) fn new(theme: &ActiveTheme) -> Self {
        Self(ControlStyle::new(modal::surface(theme)).hook(Hook::AlertDialog, theme))
    }
}

/// Draws the alerts where the system has none for apps.
pub(crate) fn init(cx: &mut App) {
    if !cfg!(any(target_os = "macos", target_os = "windows")) {
        cx.set_prompt_builder(build);
    }
}

fn build(
    level: PromptLevel,
    title: &str,
    message: Option<&str>,
    buttons: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view: Entity<Prompt> = cx.new(|cx| Prompt {
        title: SharedString::new(title),
        message: message.map(SharedString::new),
        buttons: buttons.to_vec(),
        is_destructive: level != PromptLevel::Info,
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct Prompt {
    title: SharedString,
    message: Option<SharedString>,
    buttons: Vec<PromptButton>,
    is_destructive: bool,
    focus: FocusHandle,
}

impl EventEmitter<PromptResponse> for Prompt {}

impl Focusable for Prompt {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Prompt {
    /// The only button of a message answers every key.
    fn answer(&self, wanted: impl Fn(&PromptButton) -> bool, cx: &mut Context<Self>) {
        let is_only = self.buttons.len() == 1;
        let wanted = |button: &PromptButton| is_only || wanted(button);
        if let Some(index) = self.buttons.iter().position(wanted) {
            cx.emit(PromptResponse(index));
        }
    }

    fn variant(&self, button: &PromptButton) -> ButtonVariant {
        match button {
            PromptButton::Ok(_) => ButtonVariant::Default,
            PromptButton::Other(_) if self.is_destructive => ButtonVariant::Destructive,
            PromptButton::Other(_) | PromptButton::Cancel(_) => ButtonVariant::Secondary,
        }
    }
}

impl Render for Prompt {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let styles = cx.styles();
        let theme = cx.theme().clone();
        let buttons: Vec<_> = self
            .buttons
            .iter()
            .enumerate()
            .rev()
            .map(|(index, button)| {
                Button::new(("answer", index), button.label().clone())
                    .variant(self.variant(button))
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(index))))
            })
            .collect();
        let surface = styles
            .prompt
            .0
            .apply_rest(div().id("surface"))
            .role(Role::AlertDialog)
            .aria_label(self.title.clone())
            .occlude()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.0))
            .w(rems_from_px(320.0))
            .max_w(relative(0.9))
            .p(rems_from_px(20.0))
            .text_size(theme.metrics.font_size)
            .child(
                div()
                    .font_weight(gpui::FontWeight::BOLD)
                    .child(self.title.clone()),
            )
            .when_some(self.message.clone(), |surface, message| {
                surface.child(message)
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(rems_from_px(8.0))
                    .pt(rems_from_px(8.0))
                    .children(buttons),
            );
        div()
            .id("prompt")
            .key_context(actions::PROMPT)
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &Cancel, _, cx| this.answer(PromptButton::is_cancel, cx)),
            )
            .on_action(cx.listener(|this, _: &Confirm, window, cx| {
                if !this.focus.is_focused(window) {
                    cx.propagate();
                    return;
                }
                this.answer(|button| matches!(button, PromptButton::Ok(_)), cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| {
                keep_focus(&this.focus, Window::focus_next, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| {
                keep_focus(&this.focus, Window::focus_prev, window, cx);
            }))
            .occlude()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(black().opacity(0.2))
            .theme_font(&theme.fonts.ui)
            .child(surface)
    }
}
