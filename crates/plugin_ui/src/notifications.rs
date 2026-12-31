//! What plugins show in the notification center of the system.

use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use gpui::{App, Global};
use native_ui::Notifications;
use plugin_host::{Notification, PluginId};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugins::Plugins;

struct PluginNotifications(Notifications);

impl Global for PluginNotifications {}

/// Finds the vault again when the user clicks, and keeps apart what plugins call the same.
#[derive(Serialize, Deserialize)]
struct Tag {
    vault: PathBuf,
    plugin: String,
    id: String,
}

pub(crate) fn init(cx: &mut App) {
    let notifications = Notifications::new("plugins", |tag, _, cx| open_vault_of(tag, cx), cx);
    cx.set_global(PluginNotifications(notifications));
}

fn open_vault_of(tag: &str, cx: &mut App) {
    let Ok(tag) = serde_json::from_str::<Tag>(tag) else {
        return;
    };
    workspace::open_vault(tag.vault, None, cx);
    cx.activate(true);
}

impl Plugins {
    /// A notification replaces an earlier one of the plugin with the same `id`.
    pub(crate) fn notify(&self, plugin: &PluginId, notification: Notification, cx: &App) {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = notification.details.get("id").and_then(Value::as_str);
        let id = match id {
            Some(id) => format!("own {id}"),
            None => format!("next {}", NEXT.fetch_add(1, Ordering::Relaxed)),
        };
        let tag = Tag {
            vault: self.vault_files().location().to_owned(),
            plugin: plugin.to_string(),
            id,
        };
        let shown = native_ui::Notification {
            tag: serde_json::json!(tag).to_string(),
            title: notification.title,
            body: notification.body.unwrap_or_default(),
            actions: Vec::new(),
            has_sound: notification.details.get("silent").and_then(Value::as_bool) != Some(true),
        };
        cx.global::<PluginNotifications>().0.show(shown, cx);
    }
}
