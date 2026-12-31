use std::ptr::NonNull;

use async_channel::Sender;
use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::{NSObjectProtocol, ProtocolObject};
use objc2_app_kit::{
    NSApplicationDidBecomeActiveNotification, NSTableView, NSTableViewRowSizeStyle, NSWorkspace,
    NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSNotificationName};

use crate::{Material, Settings, SidebarSize};

pub(crate) fn settings() -> Settings {
    let workspace = NSWorkspace::sharedWorkspace();
    let material = if workspace.accessibilityDisplayShouldReduceTransparency() {
        Material::Opaque
    } else {
        Material::Vibrancy
    };
    Settings {
        material,
        reduce_motion: workspace.accessibilityDisplayShouldReduceMotion(),
        increase_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        sidebar_size: sidebar_size(),
    }
}

/// AppKit tells the size only through a table that follows it.
fn sidebar_size() -> SidebarSize {
    let Some(main_thread) = MainThreadMarker::new() else {
        return SidebarSize::default();
    };
    let table = NSTableView::new(main_thread);
    table.setRowSizeStyle(NSTableViewRowSizeStyle::Default);
    match table.effectiveRowSizeStyle() {
        NSTableViewRowSizeStyle::Small => SidebarSize::Small,
        NSTableViewRowSizeStyle::Large => SidebarSize::Large,
        _ => SidebarSize::Medium,
    }
}

type Token = Retained<ProtocolObject<dyn NSObjectProtocol>>;

pub(crate) struct Observer([(Retained<NSNotificationCenter>, Token); 2]);

/// The size of sidebars has no notification, so it is read again when the user comes back from
/// the system's settings.
pub(crate) fn observe(changes: Sender<()>) -> Observer {
    // SAFETY: AppKit defines these names for as long as the process runs.
    let (accessibility, activation) = unsafe {
        (
            NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification,
            NSApplicationDidBecomeActiveNotification,
        )
    };
    let workspace = NSWorkspace::sharedWorkspace().notificationCenter();
    Observer([
        follow(workspace, accessibility, changes.clone()),
        follow(NSNotificationCenter::defaultCenter(), activation, changes),
    ])
}

fn follow(
    center: Retained<NSNotificationCenter>,
    name: &NSNotificationName,
    changes: Sender<()>,
) -> (Retained<NSNotificationCenter>, Token) {
    let notify = RcBlock::new(move |_: NonNull<NSNotification>| {
        changes.try_send(()).ok();
    });
    // SAFETY: The block only sends on a channel, which any thread may do.
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &notify)
    };
    (center, token)
}

impl Drop for Observer {
    fn drop(&mut self) {
        for (center, token) in &self.0 {
            // SAFETY: The token came from this notification center.
            unsafe { center.removeObserver((**token).as_ref()) };
        }
    }
}
