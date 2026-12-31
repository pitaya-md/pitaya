use gpui::{App, NativeView, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::core::BOOL;

use crate::{BackdropStyle, Material};

/// Mica follows the system's scheme unless the window says which one it draws.
pub(crate) fn style_window(window: &Window, style: BackdropStyle) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return;
    };
    let is_dark = BOOL::from(style.is_dark);
    // SAFETY: The window is live while it is borrowed, and the attribute is a `BOOL`.
    let result = unsafe {
        DwmSetWindowAttribute(
            HWND(handle.hwnd.get() as *mut _),
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const is_dark).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    if let Err(error) = result {
        log::error!("could not set the window's scheme: {error}");
    }
}

/// Mica belongs to the window, so no region has a surface of its own.
pub(crate) fn surface(
    _: Material,
    _: &mut Window,
    _: &mut App,
) -> anyhow::Result<Option<NativeView>> {
    Ok(None)
}
