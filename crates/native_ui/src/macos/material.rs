use std::ptr::NonNull;

use anyhow::Context as _;
use gpui::{App, NativeView, Rgba, Window};
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSColor, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView,
};

use super::window::view;
use crate::{BackdropStyle, Material};

/// GPUI gives an opaque window a black background until it has drawn a native view, and the window
/// is on screen before that. `App::set_window_appearance` already sets the scheme.
pub(crate) fn style_window(window: &Window, style: BackdropStyle) {
    if let Some(window) = view(window).and_then(|view| view.window()) {
        let Rgba { r, g, b, a } = style.window.into();
        let [r, g, b, a] = [r, g, b, a].map(f64::from);
        window.setBackgroundColor(Some(&NSColor::colorWithSRGBRed_green_blue_alpha(
            r, g, b, a,
        )));
    }
}

pub(crate) fn surface(
    material: Material,
    window: &mut Window,
    cx: &mut App,
) -> anyhow::Result<Option<NativeView>> {
    if material != Material::Vibrancy {
        return Ok(None);
    }
    let main_thread = MainThreadMarker::new().context("windows live on the main thread")?;
    let vibrancy = NSVisualEffectView::new(main_thread);
    vibrancy.setMaterial(NSVisualEffectMaterial::Sidebar);
    // The system's own sidebars look the same over every desktop.
    vibrancy.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    vibrancy.setState(NSVisualEffectState::FollowsWindowActiveState);
    // SAFETY: The view is a live `NSView` that was made here and has no superview. GPUI retains it,
    // and nothing here moves it or changes its frame.
    unsafe { NativeView::new(NonNull::from(&*vibrancy).cast(), window, cx) }.map(Some)
}
