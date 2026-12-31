use gpui::{App, Pixels, Rems, Window, rems};

use crate::{Metrics, ThemeContext};

/// The size of text in the interface that sizes in the code are meant for.
const DESIGN_FONT_SIZE: f32 = 13.0;
/// What GPUI takes one rem for in a window that sets nothing else.
const DESIGN_REM_SIZE: f32 = 16.0;

/// A size that grows with the text of the interface. `pixels` is what it is next to text of 13
/// pixels.
pub const fn rems_from_px(pixels: f32) -> Rems {
    rems(pixels / DESIGN_REM_SIZE)
}

/// A whole number, so that few sizes fall between two pixels.
pub(crate) fn rem_size(font_size: Pixels) -> Pixels {
    (font_size * (DESIGN_REM_SIZE / DESIGN_FONT_SIZE)).round()
}

impl Metrics {
    /// As [`rems_from_px`], where a size has to be calculated with.
    pub fn scaled(&self, pixels: Pixels) -> Pixels {
        rems_from_px(pixels.into()).to_pixels(rem_size(self.font_size))
    }
}

/// Gives a window the sizes of the theme. Its root calls it each time it is drawn.
pub fn set_rem_size(window: &mut Window, cx: &App) {
    window.set_rem_size(rem_size(cx.theme().metrics.font_size));
}
