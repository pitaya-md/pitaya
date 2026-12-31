use gpui::{App, Axis, IntoElement, RenderOnce, Styled, Window, div, px};

use crate::ThemeContext;

/// A hairline between groups. It says nothing to assistive technology.
#[derive(IntoElement)]
pub struct Separator {
    axis: Axis,
}

impl Separator {
    pub fn horizontal() -> Self {
        Self {
            axis: Axis::Horizontal,
        }
    }

    pub fn vertical() -> Self {
        Self {
            axis: Axis::Vertical,
        }
    }
}

impl RenderOnce for Separator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let line = div().flex_none().bg(cx.theme().colors.hairline);
        match self.axis {
            Axis::Horizontal => line.w_full().h(px(1.0)),
            Axis::Vertical => line.h_full().w(px(1.0)),
        }
    }
}
