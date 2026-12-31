use gpui::{
    App, AppContext, Context, Entity, IntoElement, Render, Window, WindowBackgroundAppearance, px,
};
use native_ui::{Backdrop, BackdropStyle};
use theme::Hook;
use ui::{HookRefinement, ThemeContext};

use crate::look;

pub(crate) fn window_background(cx: &App) -> WindowBackgroundAppearance {
    native_ui::settings(cx).material.window_background()
}

/// What the sidebar is drawn on. It has to come first in its area, below occluding content.
pub(crate) struct SidebarMaterial(Entity<Backdrop>);

impl SidebarMaterial {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let style = style(cx);
        Self(cx.new(|cx| Backdrop::new(style, window, cx)))
    }
}

fn style(cx: &App) -> BackdropStyle {
    let theme = cx.theme();
    let background = theme.hook(Hook::AppSidebar);
    let background = background.and_then(HookRefinement::background);
    BackdropStyle {
        window: look::page_color(cx),
        color: background.unwrap_or(theme.colors.sidebar.into()),
        corner_radius: px(0.),
        is_dark: theme.is_dark(),
    }
}

impl Render for SidebarMaterial {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let style = style(cx);
        self.0
            .update(cx, |backdrop, cx| backdrop.set_style(style, window, cx));
        self.0.clone()
    }
}
