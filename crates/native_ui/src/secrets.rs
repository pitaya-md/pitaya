use gpui::{App, ClipboardItem, Window};

use crate::platform;

/// Keeps other programs from reading the keyboard until it is dropped.
///
/// While it is there, it stops them for the whole computer, also those that help the user, such as
/// text expanders. So keep it only while the user types a secret in a window that is in front.
/// Only macOS has this, and only a real window asks for it, so tests change nothing.
pub struct SecureInput {
    _system: Option<platform::SecureInput>,
}

impl SecureInput {
    pub fn start(window: &Window) -> Self {
        Self {
            _system: platform::SecureInput::start(window),
        }
    }
}

/// Copies a password or a key, and asks clipboard managers not to keep it.
pub fn copy_secret(text: &str, window: &Window, cx: &mut App) {
    if !platform::copy_secret(text, window) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    }
}
