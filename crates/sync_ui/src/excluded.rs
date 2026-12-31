//! What the user keeps out of sync on this device.

use gpui::{App, Entity, ParentElement, Task, WeakEntity, Window};
use settings_ui::{SettingsRow, SettingsSection, open_settings};
use sync::{SyncPreferences, SyncRules};
use ui::{IconName, MenuItem, Toast, ToastKind};
use vault::{Snapshot, VaultPath};
use workspace::{FileMenuExtension, FileMenuExtensions, IdTaken, Workspace};

use crate::{
    VaultSync,
    exclude_dialog::{ExcludeDialog, icon_of, name_of, place_of},
    form::button,
    page::CONTENT_PAGE,
    vault_sync::{Excluded, TakenOut},
};

pub(crate) fn register(cx: &mut App) -> Result<(), IdTaken> {
    cx.observe_new::<Workspace>(|workspace, _, cx| {
        let open = workspace.vault().clone();
        let sync = VaultSync::of(&open, cx);
        cx.subscribe(&sync, |workspace, _, TakenOut(place), cx| {
                let toast =
                    Toast::new(ToastKind::Info, "This no longer syncs").description(format!(
                        "“{place}” is excluded from sync now, at least in part, and leaves the server and your other \
                     devices. Deleted Notes still has the version on the server."
                    ));
                workspace.show_toast(toast, cx);
        })
        .detach();
        cx.subscribe(&sync, |workspace, sync, Excluded(path), cx| {
            let sync = sync.downgrade();
            let undone = path.clone();
            let toast = Toast::new(
                ToastKind::Info,
                format!("“{}” no longer syncs on this computer", name_of(path)),
            )
            .description("What the server already has stays there.")
            .action("Undo", move |_, cx| {
                sync.update(cx, |sync, cx| {
                    if let Some(preferences) = sync.linked_preferences() {
                        let mut preferences = preferences.clone();
                        preferences.include(undone.as_str());
                        sync.set_preferences(preferences, cx);
                    }
                })
                .ok();
            });
            workspace.show_toast(toast, cx);
        })
        .detach();
    })
    .detach();
    let menu = FileMenuExtension::new("sync", |path, vault, cx| {
        let sync = VaultSync::of(vault, cx);
        let preferences = sync.read(cx).linked_preferences()?.clone();
        let item = item(path.as_str(), preferences, sync.downgrade());
        Some(Task::ready(Some(
            Box::new(move |menu: ui::Menu| menu.item(item)) as ui::AddItems,
        )))
    });
    FileMenuExtensions::add(menu, cx)
}

fn item(path: &str, preferences: SyncPreferences, sync: WeakEntity<VaultSync>) -> MenuItem {
    if !SyncRules::new(preferences.clone()).excludes_path(path) {
        let path = path.to_owned();
        return MenuItem::new("Exclude from Sync", move |_, cx| {
            sync.update(cx, |sync, cx| sync.exclude(&path, cx)).ok();
        })
        .icon(IconName::CloudOff);
    }
    let mut included = preferences;
    included.include(path);
    if SyncRules::new(included.clone()).excludes_path(path) {
        return MenuItem::new("Excluded from Sync…", |_, cx| {
            open_settings(Some(CONTENT_PAGE), cx);
        })
        .icon(IconName::CloudOff);
    }
    MenuItem::new("Include in Sync", move |_, cx| {
        let included = included.clone();
        sync.update(cx, |sync, cx| sync.set_preferences(included, cx))
            .ok();
    })
    .icon(IconName::Cloud)
}

/// The part of the page with everything that the user keeps out of sync.
pub(crate) fn section(sync: &Entity<VaultSync>, cx: &App) -> SettingsSection {
    let files = sync.read(cx).local_files(cx);
    let preferences = sync.read(cx).linked_preferences();
    let patterns = preferences.map_or_else(Vec::new, |known| known.excluded_paths.clone());
    let choose = {
        let sync = sync.downgrade();
        move |window: &mut Window, cx: &mut App| {
            if let Some(dialog) = ExcludeDialog::new(sync.clone(), None, window, cx) {
                ExcludeDialog::show(dialog, window, cx);
            }
        }
    };
    let choose = button("sync.exclude", "Choose…", false, false, choose);
    let choose = SettingsRow::new("sync.excluded", "Folders, Notes and Files")
        .description(match patterns.is_empty() {
            true => "Everything syncs",
            false => "These stay only on this computer",
        })
        .child(choose);
    let rows = patterns
        .into_iter()
        .map(|pattern| row(pattern, files.as_ref(), sync));
    SettingsSection::new("Excluded from Sync")
        .child(choose)
        .children(rows)
        .footer(
            "What the server and your other devices already have stays there. A synced note that \
             you move into an excluded folder is deleted there, with its earlier versions. If you \
             rename something excluded, its old name can come back from the server. An excluded \
             folder that you rename outside Pitaya syncs again.",
        )
}

fn row(pattern: String, files: Option<&Snapshot>, sync: &Entity<VaultSync>) -> SettingsRow {
    let id = format!("sync.include-{pattern}");
    let path = SyncPreferences::path_in(&pattern).and_then(|path| VaultPath::parse(&path).ok());
    let entry = path
        .as_ref()
        .and_then(|path| files?.entry(path))
        .map(|entry| (icon_of(entry), place_of(entry)));
    let (label, icon, about) = match (path, entry) {
        (Some(path), Some((icon, place))) => (name_of(&path), icon, place),
        (Some(path), None) => (
            path.as_str().to_owned().into(),
            IconName::File,
            "Not on this computer now".into(),
        ),
        (None, _) if pattern.starts_with('!') => (
            pattern[1..].to_owned().into(),
            IconName::Cloud,
            "Syncs even if something above excludes it".into(),
        ),
        (None, _) => (
            pattern.clone().into(),
            IconName::ListFilter,
            "Everything with such a name, also later".into(),
        ),
    };
    let sync = sync.downgrade();
    let include = button(id.clone(), "Sync Again", false, false, move |_, cx| {
        sync.update(cx, |sync, cx| {
            if let Some(preferences) = sync.linked_preferences() {
                let mut preferences = preferences.clone();
                preferences.excluded_paths.retain(|other| *other != pattern);
                sync.set_preferences(preferences, cx);
            }
        })
        .ok();
    });
    SettingsRow::new(format!("{id}-row"), label)
        .icon(icon)
        .description(about)
        .child(include)
}
