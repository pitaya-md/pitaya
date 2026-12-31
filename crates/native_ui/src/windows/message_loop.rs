use std::cell::RefCell;

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

/// Work and the timer that starts it.
type Waiting = (usize, Box<dyn FnOnce()>);

thread_local! {
    static WAITING: RefCell<Vec<Waiting>> = const { RefCell::new(Vec::new()) };
}

/// Runs `work` from the message loop, when nothing of GPUI is running. The menus and dialogs of the
/// system run the message loop themselves, and GPUI is stuck while that happens inside one of its
/// listeners.
pub(crate) fn on_message_loop(work: impl FnOnce() + 'static) {
    unsafe extern "system" fn run(_: HWND, _: u32, timer: usize, _: u32) {
        // SAFETY: `timer` is the one that calls this.
        if let Err(error) = unsafe { KillTimer(None, timer) } {
            log::error!("could not stop a timer: {error}");
        }
        let work = WAITING.with_borrow_mut(|waiting| {
            let index = waiting.iter().position(|(id, _)| *id == timer)?;
            Some(waiting.remove(index).1)
        });
        if let Some(work) = work {
            work();
        }
    }
    // SAFETY: `run` has the signature of a timer's callback.
    let timer = unsafe { SetTimer(None, 0, 0, Some(run)) };
    WAITING.with_borrow_mut(|waiting| waiting.push((timer, Box::new(work))));
}

pub(crate) fn handle(window: &Window) -> Option<HWND> {
    match HasWindowHandle::window_handle(window).ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}
