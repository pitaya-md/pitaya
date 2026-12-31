use async_channel::Sender;
use gpui::Window;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSColor, NSColorPanel, NSColorSpace, NSWindowWillCloseNotification};
use objc2_foundation::{NSNotification, NSNotificationCenter};

use super::window::{on_run_loop, view};

define_class!(
    // SAFETY: `NSObject` has no rules for its subclasses, and this one does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Sender<[u8; 3]>]
    #[name = "PitayaColorTarget"]
    struct ColorTarget;

    impl ColorTarget {
        #[unsafe(method(changeColor:))]
        fn change_color(&self, panel: &NSColorPanel) {
            // Patterns have no color.
            if let Some(color) = srgb(&panel.color()) {
                self.ivars().try_send(color).ok();
            }
        }

        #[unsafe(method(panelWillClose:))]
        fn panel_will_close(&self, _: &NSNotification) {
            self.ivars().close();
        }
    }

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for ColorTarget {}
);

fn srgb(color: &NSColor) -> Option<[u8; 3]> {
    let color = color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())?;
    let channels = [
        color.redComponent(),
        color.greenComponent(),
        color.blueComponent(),
    ];
    Some(channels.map(|channel| (channel.clamp(0., 1.) * 255.).round() as u8))
}

/// The app has a single panel, which goes from one target to the next.
pub(crate) struct ColorPanel {
    target: Retained<ColorTarget>,
}

pub(crate) fn show_color_panel(
    color: [u8; 3],
    colors: Sender<[u8; 3]>,
    window: &Window,
) -> Option<ColorPanel> {
    view(window)?;
    let main_thread = MainThreadMarker::new()?;
    let target = ColorTarget::alloc(main_thread).set_ivars(colors);
    // SAFETY: This is the designated initializer of `NSObject`.
    let target: Retained<ColorTarget> = unsafe { msg_send![super(target), init] };
    let shown = target.clone();
    on_run_loop(move || {
        if shown.ivars().is_closed() {
            return;
        }
        let [red, green, blue] = color.map(|channel| f64::from(channel) / 255.);
        let panel = NSColorPanel::sharedColorPanel(main_thread);
        panel.setShowsAlpha(false);
        panel.setContinuous(true);
        // Before the target, which would take it for a choice of the person.
        panel.setColor(&NSColor::colorWithSRGBRed_green_blue_alpha(
            red, green, blue, 1.,
        ));
        // SAFETY: `ColorTarget` has both methods, with these arguments. `ColorPanel` takes the
        // target away from the panel and the center before it lets go of it.
        unsafe {
            panel.setTarget(Some(&shown));
            panel.setAction(Some(sel!(changeColor:)));
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &shown,
                sel!(panelWillClose:),
                Some(NSWindowWillCloseNotification),
                Some(&panel),
            );
        }
        panel.makeKeyAndOrderFront(None);
    });
    Some(ColorPanel { target })
}

impl Drop for ColorPanel {
    fn drop(&mut self) {
        let target = self.target.clone();
        target.ivars().close();
        on_run_loop(move || {
            let panel = NSColorPanel::sharedColorPanel(target.mtm());
            // SAFETY: Neither call needs a live object, and the target still is one.
            unsafe {
                NSNotificationCenter::defaultCenter().removeObserver(&target);
                panel.setTarget(None);
                panel.setAction(None);
            }
            panel.orderOut(None);
        });
    }
}
