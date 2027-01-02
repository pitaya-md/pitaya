use gpui::{
    App, AppContext, Context, Entity, Global, IntoElement, ParentElement, Render, Styled,
    Subscription, Task, Window, div,
};
use language::tr;
use native_ui::{Notification, NotificationPermission, Notifications};
use settings::{Field, VaultSettings};
use ui::{Button, ButtonVariant, Label, Tone, rems_from_px};

use crate::{SettingsStore, VaultConfig, provide_control};

struct TestNotifications(Notifications);

impl Global for TestNotifications {}

pub(crate) fn init(cx: &mut App) {
    let notifications = Notifications::new("settings", |_, _, cx| cx.activate(true), cx);
    cx.set_global(TestNotifications(notifications));
    let build = |config: &Entity<VaultConfig>, window: &mut Window, cx: &mut App| {
        let settings = config.read(cx).settings.clone();
        cx.new(|cx| PermissionControl::new(settings, window, cx))
    };
    provide_control(Field::NotificationPermission, build, cx);
}

/// Tells whether the system lets the app show notifications, and shows one to try them.
struct PermissionControl {
    settings: Entity<SettingsStore<VaultSettings>>,
    permission: NotificationPermission,
    reading: Task<()>,
    _activation: Subscription,
}

impl PermissionControl {
    fn new(
        settings: Entity<SettingsStore<VaultSettings>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // The user changes it in the settings of the system.
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.read(cx);
            }
        });
        let mut this = Self {
            settings,
            permission: NotificationPermission::Unknown,
            reading: Task::ready(()),
            _activation: activation,
        };
        this.read(cx);
        this
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let permission = NotificationPermission::read(cx);
        self.reading = cx.spawn(async move |this, cx| {
            let permission = permission.await;
            this.update(cx, |this, cx| {
                this.permission = permission;
                cx.notify();
            })
            .ok();
        });
    }

    fn send_test(&mut self, cx: &mut Context<Self>) {
        let test = Notification {
            tag: "test".to_owned(),
            title: tr!("Test reminder").to_string(),
            body: tr!("Task reminders from Pitaya will look like this.").to_string(),
            actions: Vec::new(),
            has_sound: self.settings.read(cx).get().tasks.sound,
        };
        cx.global::<TestNotifications>().0.show(test, cx);
        let answered = NotificationPermission::ask(cx);
        self.reading = cx.spawn(async move |this, cx| {
            answered.await;
            this.update(cx, Self::read).ok();
        });
    }
}

impl Render for PermissionControl {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = match self.permission {
            NotificationPermission::Allowed => Some(tr!("Allowed")),
            NotificationPermission::Denied => Some(tr!("Blocked")),
            NotificationPermission::NotAsked => Some(tr!("Not allowed yet")),
            NotificationPermission::Unknown => None,
        };
        let button = if self.permission == NotificationPermission::Denied {
            Button::new("notification-settings", tr!("Open System Settings"))
                .on_click(|_, _, cx| NotificationPermission::open_settings(cx))
        } else {
            Button::new("notification-test", tr!("Send a Test"))
                .on_click(cx.listener(|this, _, _, cx| this.send_test(cx)))
        };
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .children(status.map(|status| Label::new(status).tone(Tone::Muted)))
            .child(button.variant(ButtonVariant::Secondary))
    }
}
