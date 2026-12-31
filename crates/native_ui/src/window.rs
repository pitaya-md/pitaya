use gpui::{Pixels, Window};

use crate::platform;

/// Puts the buttons of a window on macOS `left` from its edge, with their middle at `middle`. Their
/// size and the space between them are those of the system, which depend on the SDK that the app is
/// linked with. Does nothing on other systems.
pub fn center_window_buttons(left: Pixels, middle: Pixels, window: &Window) {
    platform::center_window_buttons(left, middle, window);
}
