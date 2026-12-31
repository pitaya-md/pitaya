use std::{
    collections::{HashMap, VecDeque},
    ptr::NonNull,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

use block2::{DynBlock, RcBlock};
use gpui::{App, AppContext, Task};
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_foundation::{NSArray, NSBundle, NSError, NSSet, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNAuthorizationStatus, UNMutableNotificationContent, UNNotification,
    UNNotificationAction, UNNotificationActionOptions, UNNotificationCategory,
    UNNotificationCategoryOptions, UNNotificationPresentationOptions, UNNotificationRequest,
    UNNotificationResponse, UNNotificationSettings, UNNotificationSound, UNUserNotificationCenter,
    UNUserNotificationCenterDelegate,
};

use crate::{Notification, NotificationPermission};

type Actions = Vec<(&'static str, &'static str)>;
type SystemDelegate = Retained<ProtocolObject<dyn UNUserNotificationCenterDelegate>>;

enum Request {
    Show(Notification),
    Dismiss(String),
}

/// The notification center of the system. GPUI has one too, which makes no sound.
pub(crate) struct NotificationCenter {
    requests: Sender<Request>,
    /// The system keeps only a weak reference.
    _delegate: Retained<Delegate>,
}

/// The system ends a process that asks for its notification center and is not in a bundle.
fn is_in_bundle() -> bool {
    NSBundle::mainBundle().bundleIdentifier().is_some()
}

impl NotificationCenter {
    /// Call it after GPUI has its handler, because answers still go there.
    pub(crate) fn new() -> Option<Self> {
        if !is_in_bundle() {
            return None;
        }
        let (requests, received) = mpsc::channel();
        let worker = thread::Builder::new().name("notifications".to_owned());
        if let Err(error) = worker.spawn(move || Worker::default().run(&received)) {
            log::error!("notifications cannot be shown with a sound: {error}");
            return None;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let delegate = Delegate::new(center.delegate());
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        Some(Self {
            requests,
            _delegate: delegate,
        })
    }

    pub(crate) fn show(&self, notification: Notification) {
        self.send(Request::Show(notification));
    }

    pub(crate) fn dismiss(&self, tag: String) {
        self.send(Request::Dismiss(tag));
    }

    fn send(&self, request: Request) {
        if self.requests.send(request).is_err() {
            log::error!("notifications stopped working");
        }
    }
}

/// Calls to the center can wait for another process, so they run on a thread of their own, in the
/// order in which they came.
#[derive(Default)]
struct Worker {
    /// The buttons that messages had so far. The system wants all of them each time one is added.
    categories: HashMap<Actions, Retained<UNNotificationCategory>>,
}

impl Worker {
    fn run(mut self, requests: &Receiver<Request>) {
        let mut waiting = VecDeque::new();
        while let Some(request) = waiting.pop_front().or_else(|| requests.recv().ok()) {
            autoreleasepool(|_| match request {
                Request::Show(notification) => {
                    wait_for_answer();
                    waiting.extend(requests.try_iter());
                    let is_dismissed = waiting.iter().any(|request| {
                        matches!(request, Request::Dismiss(tag) if *tag == notification.tag)
                    });
                    if !is_dismissed {
                        self.show(&notification);
                    }
                }
                Request::Dismiss(tag) => dismiss(&tag),
            });
        }
    }

    /// Ends when the system has the message, so that it can be dismissed right after.
    fn show(&mut self, notification: &Notification) {
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&notification.title));
        content.setBody(&NSString::from_str(&notification.body));
        if notification.has_sound {
            content.setSound(Some(&UNNotificationSound::defaultSound()));
        }
        if !notification.actions.is_empty() {
            let category = self.category(&notification.actions, &center);
            content.setCategoryIdentifier(&category);
        }
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&notification.tag),
            &content,
            None,
        );
        let (added, is_added) = mpsc::channel();
        let done = RcBlock::new(move |error| {
            log_error("a notification was not shown", error);
            added.send(()).ok();
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
        is_added.recv().ok();
    }

    fn category(
        &mut self,
        actions: &Actions,
        center: &UNUserNotificationCenter,
    ) -> Retained<NSString> {
        if let Some(category) = self.categories.get(actions) {
            return category.identifier();
        }
        let id = NSString::from_str(&format!("buttons-{}", self.categories.len()));
        let buttons = actions.iter().map(|(id, label)| {
            UNNotificationAction::actionWithIdentifier_title_options(
                &NSString::from_str(id),
                &NSString::from_str(label),
                UNNotificationActionOptions::empty(),
            )
        });
        let buttons: Vec<_> = buttons.collect();
        let category =
            UNNotificationCategory::categoryWithIdentifier_actions_intentIdentifiers_options(
                &id,
                &NSArray::from_retained_slice(&buttons),
                &NSArray::new(),
                UNNotificationCategoryOptions::empty(),
            );
        self.categories.insert(actions.clone(), category);
        let all: Vec<_> = self.categories.values().cloned().collect();
        center.setNotificationCategories(&NSSet::from_retained_slice(&all));
        id
    }
}

/// The system throws away a message that comes before the user has answered.
fn wait_for_answer() {
    let (answered, answer) = mpsc::channel();
    ask(move || {
        answered.send(()).ok();
    });
    answer.recv().ok();
}

fn dismiss(tag: &str) {
    let center = UNUserNotificationCenter::currentNotificationCenter();
    let ids = NSArray::from_retained_slice(&[NSString::from_str(tag)]);
    center.removePendingNotificationRequestsWithIdentifiers(&ids);
    center.removeDeliveredNotificationsWithIdentifiers(&ids);
}

/// The system asks the user only the first time. Later it gives the same answer at once.
fn ask(answered: impl Fn() + Send + 'static) {
    let done = RcBlock::new(move |_: Bool, error| {
        log_error("the system did not allow notifications", error);
        answered();
    });
    let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
    UNUserNotificationCenter::currentNotificationCenter()
        .requestAuthorizationWithOptions_completionHandler(options, &done);
}

fn log_error(what: &str, error: *mut NSError) {
    // SAFETY: The system passes nothing or an error that lives as long as the call.
    if let Some(error) = unsafe { error.as_ref() } {
        log::warn!("{what}: {}", error.localizedDescription());
    }
}

pub(crate) fn notification_permission(cx: &App) -> Task<NotificationPermission> {
    if !is_in_bundle() {
        return Task::ready(NotificationPermission::Unknown);
    }
    let (sender, permission) = async_channel::bounded(1);
    cx.background_spawn(async move {
        {
            let read = RcBlock::new(move |settings: NonNull<UNNotificationSettings>| {
                // SAFETY: The settings live as long as the call.
                let status = unsafe { settings.as_ref() }.authorizationStatus();
                sender.try_send(permission_of(status)).ok();
            });
            UNUserNotificationCenter::currentNotificationCenter()
                .getNotificationSettingsWithCompletionHandler(&read);
        }
        permission
            .recv()
            .await
            .unwrap_or(NotificationPermission::Unknown)
    })
}

fn permission_of(status: UNAuthorizationStatus) -> NotificationPermission {
    match status {
        UNAuthorizationStatus::NotDetermined => NotificationPermission::NotAsked,
        UNAuthorizationStatus::Denied => NotificationPermission::Denied,
        _ => NotificationPermission::Allowed,
    }
}

pub(crate) fn ask_for_notifications(cx: &App) -> Task<()> {
    if !is_in_bundle() {
        return Task::ready(());
    }
    let (sender, answer) = async_channel::bounded::<()>(1);
    cx.background_spawn(async move {
        ask(move || {
            sender.try_send(()).ok();
        });
        answer.recv().await.ok();
    })
}

pub(crate) fn open_notification_settings(cx: &App) {
    const PANE: &str = "x-apple.systempreferences:com.apple.Notifications-Settings.extension";
    match NSBundle::mainBundle().bundleIdentifier() {
        Some(id) => cx.open_url(&format!("{PANE}?id={id}")),
        None => cx.open_url(PANE),
    }
}

struct DelegateIvars {
    gpui: Option<SystemDelegate>,
}

define_class!(
    // SAFETY: NSObject has no rules for subclasses, and the class does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "PitayaNotificationDelegate"]
    #[ivars = DelegateIvars]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            done: &DynBlock<dyn Fn()>,
        ) {
            match &self.ivars().gpui {
                Some(gpui) => gpui
                    .userNotificationCenter_didReceiveNotificationResponse_withCompletionHandler(
                        center, response, done,
                    ),
                None => done.call(()),
            }
        }

        /// Without this the system shows and plays nothing while the app is in front.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _: &UNUserNotificationCenter,
            _: &UNNotification,
            done: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            done.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }
    }
);

impl Delegate {
    fn new(gpui: Option<SystemDelegate>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(DelegateIvars { gpui });
        // SAFETY: `init` is the initializer of NSObject.
        unsafe { msg_send![super(this), init] }
    }
}
