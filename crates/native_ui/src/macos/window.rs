use std::cell::Cell;

use block2::RcBlock;
use gpui::{Bounds, Pixels, Point, Window, point, px};
use objc2::rc::Retained;
use objc2_app_kit::{NSView, NSWindowButton};
use objc2_foundation::{NSPoint, NSRect, NSRunLoop, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The view that GPUI draws a window in, or `None` in tests.
pub(crate) fn view(window: &Window) -> Option<Retained<NSView>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: GPUI hands out its live view, on the main thread, where it is retained at once.
    unsafe { Retained::retain(handle.ns_view.as_ptr().cast()) }
}

pub(crate) fn center_window_buttons(left: Pixels, middle: Pixels, window: &Window) {
    let close = view(window)
        .and_then(|view| view.window())
        .and_then(|window| window.standardWindowButton(NSWindowButton::CloseButton));
    if let Some(close) = close {
        let height = px(close.frame().size.height as f32);
        window.set_traffic_light_position(point(left, middle - height / 2.));
    }
}

/// Runs `work` from the main run loop, when nothing of GPUI is running. AppKit calls back into
/// GPUI, and its menus and sheets even run the run loop themselves. GPUI is stuck while either
/// happens inside one of its tasks or listeners.
pub(crate) fn on_run_loop(work: impl FnOnce() + 'static) {
    let work = Cell::new(Some(work));
    let block = RcBlock::new(move || {
        if let Some(work) = work.take() {
            work();
        }
    });
    let run_loop = NSRunLoop::mainRunLoop();
    // SAFETY: This is called on the main thread, whose run loop runs the block there.
    unsafe { run_loop.performBlock(&block) };
    // A run loop that sleeps does not wake up for a block.
    run_loop.getCFRunLoop().wake_up();
}

/// A place in the window, in the coordinates of its view.
pub(crate) fn native_point(point: Point<Pixels>, view: &NSView) -> NSPoint {
    let (x, y) = (f64::from(point.x), f64::from(point.y));
    let y = if view.isFlipped() {
        y
    } else {
        view.bounds().size.height - y
    };
    NSPoint::new(x, y)
}

pub(crate) fn native_rect(bounds: Bounds<Pixels>, view: &NSView) -> NSRect {
    let lower = if view.isFlipped() {
        bounds.origin
    } else {
        bounds.bottom_left()
    };
    let size = NSSize::new(bounds.size.width.into(), bounds.size.height.into());
    NSRect::new(native_point(lower, view), size)
}
