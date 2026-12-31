use std::cell::RefCell;

use async_channel::{Receiver, Sender};
use block2::RcBlock;
use gpui::{App, Bounds, Pixels, Task, Window};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSButton, NSFont, NSLayoutAttribute, NSModalResponse,
    NSPopover, NSPopoverBehavior, NSPopoverDelegate, NSStackView, NSTextField,
    NSUserInterfaceLayoutOrientation, NSView, NSViewController,
};
use objc2_foundation::{NSArray, NSEdgeInsets, NSInteger, NSNotification, NSRectEdge, NSString};

use super::window::{native_rect, on_run_loop, view};
use crate::{Alert, ButtonRole};

fn answer(receiver: Receiver<Option<usize>>, window: &Window, cx: &App) -> Task<Option<usize>> {
    window.spawn(cx, async move |_| receiver.recv().await.ok().flatten())
}

fn set_role(button: &NSButton, role: ButtonRole) {
    let key = match role {
        ButtonRole::Default => "\r",
        ButtonRole::Cancel => "\u{1b}",
        ButtonRole::Normal | ButtonRole::Destructive => "",
    };
    button.setKeyEquivalent(&NSString::from_str(key));
    button.setHasDestructiveAction(role == ButtonRole::Destructive);
}

pub(crate) fn show_alert(
    alert: &Alert,
    window: &mut Window,
    cx: &mut App,
) -> Option<Task<Option<usize>>> {
    let view = view(window)?;
    let (sender, receiver) = async_channel::bounded(1);
    let native = NSAlert::new(MainThreadMarker::new()?);
    native.setMessageText(&NSString::from_str(&alert.title));
    native.setInformativeText(&NSString::from_str(&alert.message));
    for button in &alert.buttons {
        let native = native.addButtonWithTitle(&NSString::from_str(&button.label));
        set_role(&native, button.role);
    }
    on_run_loop(move || {
        let Some(window) = view.window() else {
            return;
        };
        let answered = RcBlock::new(move |response: NSModalResponse| {
            let button = usize::try_from(response - NSAlertFirstButtonReturn).ok();
            sender.try_send(button).ok();
        });
        native.beginSheetModalForWindow_completionHandler(&window, Some(&answered));
    });
    Some(answer(receiver, window, cx))
}

struct OpenPopover {
    answer: Sender<Option<usize>>,
    /// Nothing else retains either of them, so they hold each other until the popover closes.
    popover: RefCell<Option<Retained<NSPopover>>>,
    itself: RefCell<Option<Retained<PopoverTarget>>>,
}

define_class!(
    // SAFETY: `NSObject` has no rules for its subclasses, and this one does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = OpenPopover]
    #[name = "PitayaPopoverTarget"]
    struct PopoverTarget;

    impl PopoverTarget {
        #[unsafe(method(press:))]
        fn press(&self, button: &NSButton) {
            let button = usize::try_from(button.tag()).ok();
            self.ivars().answer.try_send(button).ok();
            let popover = self.ivars().popover.borrow().clone();
            if let Some(popover) = popover {
                popover.close();
            }
        }
    }

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for PopoverTarget {}

    // SAFETY: The method has the signature that the protocol declares.
    unsafe impl NSPopoverDelegate for PopoverTarget {
        #[unsafe(method(popoverDidClose:))]
        fn did_close(&self, _: &NSNotification) {
            self.ivars().answer.try_send(None).ok();
            let held = (self.ivars().popover.take(), self.ivars().itself.take());
            // The popover is still in the middle of telling its delegate.
            on_run_loop(move || drop(held));
        }
    }
);

const POPOVER_WIDTH: f64 = 260.0;
const POPOVER_PADDING: f64 = 16.0;

pub(crate) fn show_popover(
    alert: &Alert,
    anchor: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Task<Option<usize>>> {
    let view = view(window)?;
    let main_thread = MainThreadMarker::new()?;
    let (sender, receiver) = async_channel::bounded(1);
    let target = PopoverTarget::alloc(main_thread).set_ivars(OpenPopover {
        answer: sender,
        popover: RefCell::default(),
        itself: RefCell::default(),
    });
    // SAFETY: This is the designated initializer of `NSObject`.
    let target: Retained<PopoverTarget> = unsafe { msg_send![super(target), init] };
    let popover = NSPopover::new(main_thread);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setDelegate(Some(ProtocolObject::from_ref(&*target)));
    let controller = NSViewController::new(main_thread);
    controller.setView(&popover_content(alert, &target, main_thread));
    popover.setContentViewController(Some(&controller));
    on_run_loop(move || {
        target.ivars().popover.replace(Some(popover.clone()));
        target.ivars().itself.replace(Some(target.clone()));
        let anchor = native_rect(anchor, &view);
        let below = if view.isFlipped() {
            NSRectEdge::MaxY
        } else {
            NSRectEdge::MinY
        };
        popover.showRelativeToRect_ofView_preferredEdge(anchor, &view, below);
    });
    Some(answer(receiver, window, cx))
}

fn popover_content(
    alert: &Alert,
    target: &PopoverTarget,
    main_thread: MainThreadMarker,
) -> Retained<NSView> {
    let label = |text: &str, font: &NSFont| -> Retained<NSView> {
        let label = NSTextField::wrappingLabelWithString(&NSString::from_str(text), main_thread);
        label.setFont(Some(font));
        Retained::into_super(Retained::into_super(label))
    };
    let title = label(
        &alert.title,
        &NSFont::boldSystemFontOfSize(NSFont::systemFontSize()),
    );
    let message = label(
        &alert.message,
        &NSFont::systemFontOfSize(NSFont::smallSystemFontSize()),
    );
    let buttons: Vec<Retained<NSView>> = alert
        .buttons
        .iter()
        .enumerate()
        .rev()
        .map(|(index, button)| {
            // SAFETY: `target` implements `press:`, which takes the button. It outlives the popover
            // that holds the button.
            let native = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(&button.label),
                    Some(target),
                    Some(sel!(press:)),
                    main_thread,
                )
            };
            native.setTag(index as NSInteger);
            set_role(&native, button.role);
            Retained::into_super(Retained::into_super(native))
        })
        .collect();
    let stack = |views: &[Retained<NSView>]| {
        NSStackView::stackViewWithViews(&NSArray::from_retained_slice(views), main_thread)
    };
    let content = stack(&[title, message, Retained::into_super(stack(&buttons))]);
    content.setOrientation(NSUserInterfaceLayoutOrientation::Vertical);
    content.setAlignment(NSLayoutAttribute::Leading);
    content.setEdgeInsets(NSEdgeInsets {
        top: POPOVER_PADDING,
        left: POPOVER_PADDING,
        bottom: POPOVER_PADDING,
        right: POPOVER_PADDING,
    });
    content
        .widthAnchor()
        .constraintEqualToConstant(POPOVER_WIDTH)
        .setActive(true);
    Retained::into_super(content)
}
