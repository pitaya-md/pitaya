use std::sync::Arc;

use gpui::{
    App, Div, ElementId, FocusHandle, Hsla, Pixels, SharedString, Styled, Window, black, div, px,
    white,
};

use crate::ActiveTheme;

/// The sizes that controls come in. `Regular` fits a page, and the smaller ones fit bars.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ControlSize {
    Mini,
    Small,
    #[default]
    Regular,
    Large,
}

impl ControlSize {
    pub(crate) fn height(self, theme: &ActiveTheme) -> Pixels {
        let metrics = &theme.metrics;
        match self {
            Self::Mini => metrics.control_height_mini,
            Self::Small => metrics.control_height_small,
            Self::Regular => metrics.control_height,
            Self::Large => metrics.control_height_large,
        }
    }

    /// Every control is a capsule.
    pub(crate) fn radius(self, theme: &ActiveTheme) -> Pixels {
        self.height(theme) / 2.0
    }

    pub(crate) fn font_size(self, theme: &ActiveTheme) -> Pixels {
        let font_size = theme.metrics.font_size;
        match self {
            Self::Mini => font_size - px(1.0),
            Self::Small | Self::Regular => font_size,
            Self::Large => font_size + px(1.0),
        }
    }
}

/// How much more of the text color a control has while it is pressed.
const PRESSED: f32 = 0.095;
/// How much of the text color the fill of a control that is on has over the accent color.
const FILL_SHADE: f32 = 0.024;

/// The colors of controls in one window. The accent color only shows in the active window.
pub(crate) struct Shades<'a> {
    theme: &'a ActiveTheme,
    is_active: bool,
}

impl<'a> Shades<'a> {
    pub(crate) fn new(theme: &'a ActiveTheme, window: &Window) -> Self {
        Self {
            theme,
            is_active: window.is_window_active(),
        }
    }

    fn ink(&self, alpha: f32) -> Hsla {
        ink(self.theme).opacity(alpha)
    }

    /// The fill of what is on or selected. `inactive` is how much of the text color it has in a
    /// window that is not active.
    pub(crate) fn on(&self, inactive: f32) -> Hsla {
        if self.is_active {
            over(self.theme.colors.accent, self.ink(FILL_SHADE))
        } else {
            self.ink(inactive)
        }
    }

    /// A mark on [`on`](Self::on).
    pub(crate) fn mark(&self) -> Hsla {
        if self.is_active {
            self.theme.colors.text_on_accent
        } else {
            self.theme.colors.text
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.is_active
    }
}

fn ink(theme: &ActiveTheme) -> Hsla {
    if theme.is_dark() { white() } else { black() }
}

/// The color of a control while it is pressed.
pub(crate) fn pressed(color: Hsla, theme: &ActiveTheme) -> Hsla {
    over(color, ink(theme).opacity(PRESSED))
}

/// What `top` over `bottom` looks like. It is as translucent as the two together.
pub(crate) fn over(bottom: Hsla, top: Hsla) -> Hsla {
    let (bottom, top) = (bottom.to_rgb(), top.to_rgb());
    let alpha = top.a + bottom.a * (1.0 - top.a);
    if alpha == 0.0 {
        return gpui::transparent_black();
    }
    let channel = |bottom_channel: f32, top_channel: f32| -> f32 {
        (top_channel * top.a + bottom_channel * bottom.a * (1.0 - top.a)) / alpha
    };
    gpui::Rgba {
        r: channel(bottom.r, top.r),
        g: channel(bottom.g, top.g),
        b: channel(bottom.b, top.b),
        a: alpha,
    }
    .into()
}

/// The focus of a control that keeps no state of its own.
pub(crate) fn control_focus(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    let key = ElementId::NamedChild(Arc::new(id.clone()), SharedString::new_static("focus"));
    window
        .use_keyed_state(key, cx, |_, cx| cx.focus_handle().tab_stop(true))
        .read(cx)
        .clone()
}

const RING_WIDTH: Pixels = px(2.0);
/// The space between a control and its ring.
const RING_GAP: Pixels = px(2.0);

/// The ring around a control that has the keyboard's focus. A press with the mouse shows none.
pub(crate) fn focus_ring(
    focus: &FocusHandle,
    radius: Pixels,
    theme: &ActiveTheme,
    window: &Window,
) -> Option<Div> {
    let is_visible = focus.is_focused(window) && window.last_input_was_keyboard();
    is_visible.then(|| {
        let ring = outline(RING_WIDTH, radius + RING_GAP, theme.colors.border_focus);
        ring.inset(-RING_WIDTH - RING_GAP)
    })
}

/// A line around its parent, which takes no room.
pub(crate) fn outline(width: Pixels, radius: Pixels, color: Hsla) -> Div {
    div()
        .absolute()
        .inset(-width)
        .border(width)
        .border_color(color)
        .rounded(radius + width)
}
