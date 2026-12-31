use gpui::Window;
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::{NSString, ns_string};

use super::window::view;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn EnableSecureEventInput() -> i32;
    fn DisableSecureEventInput() -> i32;
}

/// The system counts how often a program asks for it, so each start needs one end.
pub(crate) struct SecureInput(());

impl SecureInput {
    pub(crate) fn start(window: &Window) -> Option<Self> {
        view(window)?;
        Self::switch_on()
    }

    fn switch_on() -> Option<Self> {
        // SAFETY: It takes nothing and only changes a counter of this process.
        let status = unsafe { EnableSecureEventInput() };
        if status != 0 {
            log::warn!("the system did not protect the keyboard: {status}");
            return None;
        }
        Some(Self(()))
    }
}

impl Drop for SecureInput {
    fn drop(&mut self) {
        // SAFETY: It takes nothing and undoes the one call in `start`.
        let status = unsafe { DisableSecureEventInput() };
        if status != 0 {
            log::warn!("the system still protects the keyboard: {status}");
        }
    }
}

/// Answers whether the system's clipboard has the text now.
pub(crate) fn copy_secret(text: &str, window: &Window) -> bool {
    view(window).is_some() && copy_to(&NSPasteboard::generalPasteboard(), text)
}

fn copy_to(pasteboard: &NSPasteboard, text: &str) -> bool {
    pasteboard.clearContents();
    // SAFETY: AppKit sets this constant before any code of the app runs.
    let plain = unsafe { NSPasteboardTypeString };
    let is_copied = pasteboard.setString_forType(&NSString::from_str(text), plain);
    let concealed = ns_string!("org.nspasteboard.ConcealedType");
    is_copied && pasteboard.setString_forType(ns_string!(""), concealed)
}

#[cfg(test)]
mod tests {
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::ns_string;

    use super::{SecureInput, copy_to};

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        fn IsSecureEventInputEnabled() -> u8;
    }

    #[test]
    fn clipboard_managers_are_asked_to_skip_a_secret() {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        assert!(copy_to(&pasteboard, "secret"));
        // SAFETY: AppKit sets this constant before any code of the test runs.
        let plain = unsafe { NSPasteboardTypeString };
        let copied = pasteboard.stringForType(plain);
        assert_eq!(copied.unwrap().to_string(), "secret");
        let mark = ns_string!("org.nspasteboard.ConcealedType");
        assert!(pasteboard.stringForType(mark).is_some());
        pasteboard.clearContents();
    }

    #[test]
    #[ignore = "protects the keyboard of the whole computer for a moment"]
    fn the_keyboard_is_protected_until_the_end() {
        // SAFETY: It takes nothing and only reads a flag of the system.
        let is_protected = || unsafe { IsSecureEventInputEnabled() } != 0;
        assert!(!is_protected());
        let input = SecureInput::switch_on().unwrap();
        assert!(is_protected());
        drop(input);
        assert!(!is_protected());
    }
}
