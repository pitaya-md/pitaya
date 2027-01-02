use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use async_channel::Receiver;
use gpui::{Keystroke, SharedString, Window};
use icons::IconName;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOn, NSEventModifierFlags, NSMenu, NSMenuDelegate, NSMenuItem,
};
use objc2_foundation::{NSInteger, NSString, NSUserDefaults};

use super::icon::icon_image;
use super::window::{native_point, on_run_loop, view};
use crate::{Menu, MenuEntry, MenuItem, MenuPlace};

/// The space between a button and the menu below it.
const BUTTON_GAP: f64 = 6.0;

/// A menu that takes longer to open is written to the log.
const SLOW: Duration = Duration::from_millis(100);

struct Choices {
    menu: Menu,
    asked: Instant,
    on_choose: Box<dyn Fn(usize)>,
}

define_class!(
    // SAFETY: `NSObject` has no rules for its subclasses, and this one does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Choices]
    #[name = "PitayaMenuTarget"]
    struct MenuTarget;

    impl MenuTarget {
        #[unsafe(method(choose:))]
        fn choose(&self, item: &NSMenuItem) {
            if let Ok(id) = usize::try_from(item.tag()) {
                (self.ivars().on_choose)(id);
            }
        }
    }

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for MenuTarget {}

    // SAFETY: The methods have the signatures that the protocol declares.
    unsafe impl NSMenuDelegate for MenuTarget {
        #[unsafe(method(menuWillOpen:))]
        fn will_open(&self, menu: &NSMenu) {
            set_shortcuts(menu, &self.ivars().menu, true);
            let waited = self.ivars().asked.elapsed();
            if waited > SLOW {
                log::warn!("the system took {} ms to open a menu", waited.as_millis());
            }
        }

        #[unsafe(method(menuDidClose:))]
        fn did_close(&self, menu: &NSMenu) {
            set_shortcuts(menu, &self.ivars().menu, false);
        }
    }
);

/// A menu with what hears about its choices, which its items do not retain.
pub(crate) struct NativeMenu {
    pub(crate) menu: Retained<NSMenu>,
    _target: Retained<MenuTarget>,
}

impl NativeMenu {
    pub(crate) fn new(
        menu: &Menu,
        on_choose: impl Fn(usize) + 'static,
        main_thread: MainThreadMarker,
    ) -> Self {
        let target = MenuTarget::alloc(main_thread).set_ivars(Choices {
            menu: menu.clone(),
            asked: Instant::now(),
            on_choose: Box::new(on_choose),
        });
        // SAFETY: This is the designated initializer of `NSObject`.
        let target: Retained<MenuTarget> = unsafe { msg_send![super(target), init] };
        let menu = native_menu(menu, &target, main_thread);
        // AppKit takes a shortcut away from the menu bar while a toolbar's menu has it too, so
        // menus have theirs only while they are open.
        menu.setDelegate(Some(ProtocolObject::from_ref(&*target)));
        Self {
            menu,
            _target: target,
        }
    }
}

fn native_menu(
    menu: &Menu,
    target: &MenuTarget,
    main_thread: MainThreadMarker,
) -> Retained<NSMenu> {
    let native = NSMenu::new(main_thread);
    native.setAutoenablesItems(false);
    for entry in &menu.entries {
        let item = match entry {
            MenuEntry::Item(item) => native_item(item, target, main_thread),
            MenuEntry::Submenu { label, icon, menu } => {
                let item = NSMenuItem::new(main_thread);
                item.setTitle(&NSString::from_str(label));
                item.setSubmenu(Some(&native_menu(menu, target, main_thread)));
                set_icon(&item, *icon);
                item
            }
            MenuEntry::Heading(heading) => {
                NSMenuItem::sectionHeaderWithTitle(&NSString::from_str(heading), main_thread)
            }
            MenuEntry::Separator => NSMenuItem::separatorItem(main_thread),
        };
        native.addItem(&item);
    }
    native
}

fn set_shortcuts(native: &NSMenu, menu: &Menu, is_shown: bool) {
    for (native, entry) in native.itemArray().iter().zip(&menu.entries) {
        match entry {
            MenuEntry::Item(MenuItem {
                shortcut: Some(shortcut),
                ..
            }) => {
                let shortcut = key_equivalent(shortcut).filter(|_| is_shown);
                let none = (String::new(), NSEventModifierFlags::empty());
                let (key, modifiers) = shortcut.unwrap_or(none);
                native.setKeyEquivalent(&NSString::from_str(&key));
                native.setKeyEquivalentModifierMask(modifiers);
            }
            MenuEntry::Submenu { menu, .. } => {
                if let Some(native) = native.submenu() {
                    set_shortcuts(&native, menu, is_shown);
                }
            }
            MenuEntry::Item(_) | MenuEntry::Heading(_) | MenuEntry::Separator => {}
        }
    }
}

fn native_item(
    item: &MenuItem,
    target: &MenuTarget,
    main_thread: MainThreadMarker,
) -> Retained<NSMenuItem> {
    let native = NSMenuItem::new(main_thread);
    native.setTitle(&NSString::from_str(&item.label));
    native.setEnabled(item.is_enabled);
    native.setTag(item.id as NSInteger);
    if item.is_checked {
        native.setState(NSControlStateValueOn);
    }
    set_icon(&native, item.icon);
    // SAFETY: `target` implements `choose:`, which takes the item. Its owner keeps it for as long
    // as the menu can send the action.
    unsafe {
        native.setTarget(Some(target));
        native.setAction(Some(sel!(choose:)));
    }
    native
}

fn set_icon(item: &NSMenuItem, icon: Option<IconName>) {
    let Some(image) = icon.and_then(icon_image) else {
        return;
    };
    item.setImage(Some(&image));
    // macOS 27 hides the images of menu items unless they ask to be seen.
    const VISIBLE: NSInteger = 1;
    if item.respondsToSelector(sel!(setPreferredImageVisibility:)) {
        // SAFETY: The item has this setter, whose argument is an enumeration of `NSInteger`.
        unsafe { msg_send![item, setPreferredImageVisibility: VISIBLE] }
    }
}

/// How AppKit writes a shortcut, or `None` for a key that it cannot show.
fn key_equivalent(keystroke: &Keystroke) -> Option<(String, NSEventModifierFlags)> {
    let function_key = |key: &str| -> Option<char> {
        let number: u32 = key.strip_prefix('f')?.parse().ok()?;
        (1..=35)
            .contains(&number)
            .then(|| char::from_u32(0xf703 + number))?
    };
    let key = match keystroke.key.as_str() {
        "enter" => '\r',
        "tab" => '\t',
        "space" => ' ',
        "escape" => '\u{1b}',
        "backspace" => '\u{8}',
        "up" => '\u{f700}',
        "down" => '\u{f701}',
        "left" => '\u{f702}',
        "right" => '\u{f703}',
        "delete" => '\u{f728}',
        "home" => '\u{f729}',
        "end" => '\u{f72b}',
        "pageup" => '\u{f72c}',
        "pagedown" => '\u{f72d}',
        key => {
            let mut characters = key.chars();
            match (characters.next()?, characters.next()) {
                (only, None) => only,
                _ => function_key(key)?,
            }
        }
    };
    let held = keystroke.modifiers;
    let modifiers = [
        (held.platform, NSEventModifierFlags::Command),
        (held.shift, NSEventModifierFlags::Shift),
        (held.alt, NSEventModifierFlags::Option),
        (held.control, NSEventModifierFlags::Control),
        (held.function, NSEventModifierFlags::Function),
    ];
    let modifiers = modifiers
        .into_iter()
        .filter(|(is_held, _)| *is_held)
        .fold(NSEventModifierFlags::empty(), |all, (_, flag)| all | flag);
    Some((key.to_string(), modifiers))
}

pub(crate) fn has_menus(window: &Window) -> bool {
    view(window).is_some()
}

pub(crate) fn show_menu(menu: &Menu, place: MenuPlace, window: &Window) -> Receiver<Option<usize>> {
    let (sender, receiver) = async_channel::bounded(1);
    let (Some(view), Some(main_thread)) = (view(window), MainThreadMarker::new()) else {
        return receiver;
    };
    let chosen = Rc::new(Cell::new(None));
    let on_choose = {
        let chosen = chosen.clone();
        move |id| chosen.set(Some(id))
    };
    let native = NativeMenu::new(menu, on_choose, main_thread);
    on_run_loop(move || {
        let menu = &native.menu;
        let location = match place {
            MenuPlace::At(position) => native_point(position, &view),
            MenuPlace::Below(button) => {
                let mut below = native_point(button.bottom_left(), &view);
                below.y += if view.isFlipped() {
                    BUTTON_GAP
                } else {
                    -BUTTON_GAP
                };
                below
            }
        };
        menu.popUpMenuPositioningItem_atLocation_inView(None, location, Some(&view));
        // A choice through assistive technology arrives only after the menu has closed.
        on_run_loop(move || {
            sender.try_send(chosen.take()).ok();
            drop(native);
        });
    });
    receiver
}

/// GPUI builds the menu bar at once, but it may be called while the app still launches.
pub(crate) fn finish_menu_bar(icons: &[(SharedString, IconName)], windows: SharedString) {
    let icons = icons.to_vec();
    on_run_loop(move || {
        let Some(main_thread) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(main_thread);
        if let Some(menu) = app.mainMenu() {
            set_icons(&menu, &icons);
            // GPUI only knows this menu by its English title.
            let title = NSString::from_str(&windows);
            let windows = menu.itemWithTitle(&title).and_then(|item| item.submenu());
            app.setWindowsMenu(windows.as_deref());
        }
    });
}

pub(crate) fn show_about_panel() {
    if let Some(main_thread) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main_thread).orderFrontStandardAboutPanel(None);
    }
}

pub(crate) fn bring_all_to_front() {
    if let Some(main_thread) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main_thread).arrangeInFront(None);
    }
}

/// AppKit adds its own item for full screen to the View menu, next to the one of the app.
pub(crate) fn keep_full_screen_item() {
    let name = NSString::from_str("NSFullScreenMenuItemEverywhere");
    NSUserDefaults::standardUserDefaults().setBool_forKey(false, &name);
}

fn set_icons(menu: &NSMenu, icons: &[(SharedString, IconName)]) {
    for item in menu.itemArray().iter() {
        let title = item.title().to_string();
        let icon = icons.iter().find(|(named, _)| *named == title);
        set_icon(&item, icon.map(|(_, icon)| *icon));
        if let Some(submenu) = item.submenu() {
            set_icons(&submenu, icons);
        }
    }
}
