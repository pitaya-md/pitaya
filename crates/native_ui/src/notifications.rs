use std::{collections::HashMap, rc::Rc};

use gpui::{App, Global, SystemNotification, SystemNotificationAction, Task};

use crate::platform::{self, NotificationCenter};

type OnResponse = Rc<dyn Fn(&str, Option<&str>, &mut App)>;

struct Shared {
    owners: HashMap<&'static str, OnResponse>,
    /// Nothing where GPUI shows the messages.
    center: Option<NotificationCenter>,
}

impl Global for Shared {}

/// What the user lets the app show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotificationPermission {
    Allowed,
    Denied,
    /// The system asks before the first message.
    NotAsked,
    /// The system does not tell.
    Unknown,
}

impl NotificationPermission {
    pub fn read(cx: &App) -> Task<Self> {
        platform::notification_permission(cx)
    }

    /// Lets the system ask the user, unless they answered before, and waits for the answer.
    pub fn ask(cx: &App) -> Task<()> {
        platform::ask_for_notifications(cx)
    }

    /// Opens the settings of the system where the user can change it.
    pub fn open_settings(cx: &App) {
        platform::open_notification_settings(cx);
    }
}

/// The notifications of one part of the app. The system knows a single handler for the whole app, so
/// every part shows its notifications through this.
///
/// macOS shows them only for an app in a bundle, and asks the user before the first one.
#[derive(Clone, Copy, Debug)]
pub struct Notifications {
    owner: &'static str,
}

/// A message in the notification center of the system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    /// Names it among those of the same owner. It replaces an earlier one with the same tag.
    pub tag: String,
    pub title: String,
    pub body: String,
    /// The id and the label of each button.
    pub actions: Vec<(&'static str, &'static str)>,
    /// Only counts where [`Notifications::HAVE_SOUND`]. The other systems decide it themselves.
    pub has_sound: bool,
}

impl Notifications {
    /// Whether the app chooses if a message makes a sound.
    pub const HAVE_SOUND: bool = cfg!(target_os = "macos");

    /// `on_response` gets the tag and the id of the button, or no button for a click on the message.
    /// The message can be one from before the app started. `owner` has no colon.
    pub fn new(
        owner: &'static str,
        on_response: impl Fn(&str, Option<&str>, &mut App) + 'static,
        cx: &mut App,
    ) -> Self {
        if !cx.has_global::<Shared>() {
            cx.on_system_notification_response(|response, cx| {
                let Some((owner, tag)) = response.tag.split_once(':') else {
                    return;
                };
                let on_response = cx.global::<Shared>().owners.get(owner).cloned();
                if let Some(on_response) = on_response {
                    on_response(tag, response.action_id.as_deref(), cx);
                }
            });
            cx.set_global(Shared {
                owners: HashMap::new(),
                center: NotificationCenter::new(),
            });
        }
        let owners = &mut cx.global_mut::<Shared>().owners;
        owners.insert(owner, Rc::new(on_response));
        Self { owner }
    }

    fn full_tag(self, tag: &str) -> String {
        format!("{}:{tag}", self.owner)
    }

    pub fn show(self, notification: Notification, cx: &App) {
        let tag = self.full_tag(&notification.tag);
        if let Some(center) = &cx.global::<Shared>().center {
            return center.show(Notification {
                tag,
                ..notification
            });
        }
        let actions = notification.actions.into_iter();
        let actions = actions.map(|(id, label)| SystemNotificationAction {
            id: id.into(),
            label: label.into(),
        });
        cx.show_system_notification(SystemNotification {
            tag: tag.into(),
            title: notification.title.into(),
            body: notification.body.into(),
            actions: actions.collect(),
        });
    }

    /// Takes a message out of the notification center, where the system allows it.
    pub fn dismiss(self, tag: &str, cx: &App) {
        let tag = self.full_tag(tag);
        match &cx.global::<Shared>().center {
            Some(center) => center.dismiss(tag),
            None => cx.dismiss_system_notification(&tag).detach(),
        }
    }
}
