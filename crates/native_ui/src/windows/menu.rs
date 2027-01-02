use async_channel::Receiver;
use gpui::{Keystroke, SharedString, Window};
use icons::IconName;
use windows::Win32::Foundation::POINT;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, HMENU, MENU_ITEM_FLAGS, MF_CHECKED, MF_GRAYED,
    MF_POPUP, MF_SEPARATOR, MF_STRING, SetForegroundWindow, TPM_LEFTALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TPM_TOPALIGN, TrackPopupMenuEx,
};
use windows::core::{HSTRING, PCWSTR, Result};

use super::message_loop::{handle, on_message_loop};
use crate::{Menu, MenuEntry, MenuPlace};

/// What Windows writes beside an item, such as `Ctrl+Shift+N`.
fn shortcut_text(shortcut: &Keystroke) -> String {
    let held = shortcut.modifiers;
    let modifiers = [
        (held.platform, "Win"),
        (held.control, "Ctrl"),
        (held.alt, "Alt"),
        (held.shift, "Shift"),
    ];
    let mut text = String::new();
    for (_, name) in modifiers.iter().filter(|(is_held, _)| *is_held) {
        text.push_str(name);
        text.push('+');
    }
    let mut key = shortcut.key.chars();
    text.extend(key.next().into_iter().flat_map(char::to_uppercase));
    text.push_str(key.as_str());
    text
}

/// The menu and those in it, until it goes away.
struct NativeMenu(HMENU);

impl NativeMenu {
    fn new(menu: &Menu) -> Result<Self> {
        // SAFETY: This only makes a menu, which `drop` destroys.
        let native = Self(unsafe { CreatePopupMenu() }?);
        for entry in &menu.entries {
            match entry {
                MenuEntry::Item(item) => {
                    let label = match &item.shortcut {
                        Some(shortcut) => format!("{}\t{}", item.label, shortcut_text(shortcut)),
                        None => item.label.to_string(),
                    };
                    let mut flags = MF_STRING;
                    if item.is_checked {
                        flags |= MF_CHECKED;
                    }
                    if !item.is_enabled {
                        flags |= MF_GRAYED;
                    }
                    // The system answers with zero for no item.
                    native.append(flags, item.id + 1, &label)?;
                }
                MenuEntry::Submenu { label, menu, .. } => {
                    let submenu = Self::new(menu)?;
                    native.append(MF_POPUP, submenu.0.0 as usize, label)?;
                    // The menu that holds it destroys it.
                    std::mem::forget(submenu);
                }
                MenuEntry::Heading(heading) => native.append(MF_GRAYED, 0, heading)?,
                MenuEntry::Separator => native.append(MF_SEPARATOR, 0, "")?,
            }
        }
        Ok(native)
    }

    fn append(&self, flags: MENU_ITEM_FLAGS, id: usize, label: &str) -> Result<()> {
        let label = HSTRING::from(label.replace('&', "&&"));
        // SAFETY: The menu is live, and the system copies the label.
        unsafe { AppendMenuW(self.0, flags, id, PCWSTR(label.as_ptr())) }
    }
}

impl Drop for NativeMenu {
    fn drop(&mut self) {
        // SAFETY: Nothing else destroys the menu.
        if let Err(error) = unsafe { DestroyMenu(self.0) } {
            log::error!("could not destroy a menu: {error}");
        }
    }
}

pub(crate) fn has_menus(window: &Window) -> bool {
    handle(window).is_some()
}

pub(crate) fn show_menu(menu: &Menu, place: MenuPlace, window: &Window) -> Receiver<Option<usize>> {
    let (sender, receiver) = async_channel::bounded(1);
    let Some(window_handle) = handle(window) else {
        return receiver;
    };
    let menu = match NativeMenu::new(menu) {
        Ok(menu) => menu,
        Err(error) => {
            log::error!("could not make a menu: {error}");
            return receiver;
        }
    };
    let position = match place {
        MenuPlace::At(position) => position,
        MenuPlace::Below(button) => button.bottom_left(),
    };
    let scale = window.scale_factor();
    let mut position = POINT {
        x: (f32::from(position.x) * scale).round() as i32,
        y: (f32::from(position.y) * scale).round() as i32,
    };
    on_message_loop(move || {
        let flags = TPM_LEFTALIGN | TPM_TOPALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD;
        // SAFETY: The menu is live, and the calls fail for a window that has closed since.
        let chosen = unsafe {
            if !ClientToScreen(window_handle, &mut position).as_bool() {
                return;
            }
            // Without the focus, the menu would stay open when the user clicks elsewhere. It opens
            // without it all the same.
            let _ = SetForegroundWindow(window_handle);
            TrackPopupMenuEx(menu.0, flags.0, position.x, position.y, window_handle, None)
        };
        let chosen = usize::try_from(chosen.0).ok();
        sender
            .try_send(chosen.and_then(|id| id.checked_sub(1)))
            .ok();
    });
    receiver
}

/// Windows draws no app menu bar here, so there is nothing to add icons to.
pub(crate) fn finish_menu_bar(_: &[(SharedString, IconName)], _: SharedString) {}
