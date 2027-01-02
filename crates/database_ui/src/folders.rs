use gpui::{App, AsyncApp, Context, Entity, Task, Window};
use language::tr;
use live_index::LiveIndex;
use markdown::{Frontmatter, Patch, PatchError, PropertyChange, patch_frontmatter};
use note_edit::edit_note;
use properties::{
    PropertyMap,
    database::{DatabaseConfig, DatabaseNote, database_note_path, is_row_path},
};
use serde_json::Value;
use ui::{Alert, AlertButton, ButtonRole, IconName, Toast, ToastKind, show_alert};
use vault::VaultPath;
use workspace::{Command, Commands, IdTaken, Location, MenuName, OpenVault, Workspace};

use crate::{
    DatabasePage, new_database,
    open_database::{DATABASE_KEY, is_database},
};

pub(crate) fn init(cx: &mut App) -> Result<(), IdTaken> {
    let commands = [
        Command::in_workspace("database.new", tr!("New Database…"), new_database::ask)
            .icon(IconName::Table)
            .menu(MenuName::File, 0)
            .place_menu(0),
        Command::in_workspace(
            "database.open",
            tr!("Open Database"),
            |workspace, window, cx| match target_folder(workspace, window, cx) {
                Some(folder) => open_folder(workspace, &folder, window, cx),
                None => ask_for_folder(workspace, cx),
            },
        )
        .icon(IconName::Table),
        Command::in_workspace(
            "database.convert-folder",
            tr!("Turn Folder into Database"),
            |workspace, window, cx| match target_folder(workspace, window, cx) {
                Some(folder) => convert_folder(workspace, folder, window, cx),
                None => ask_for_folder(workspace, cx),
            },
        )
        .icon(IconName::Table)
        .folder_menu(1),
        Command::in_workspace(
            "database.remove",
            tr!("Remove Database Views…"),
            |workspace, window, cx| match target_folder(workspace, window, cx) {
                Some(folder) => remove_views(folder, window, cx),
                None => ask_for_folder(workspace, cx),
            },
        )
        .icon(IconName::Folder)
        .folder_page_menu(1),
    ];
    Commands::register(tr!("Databases"), commands, cx)
}

/// The folder that the user means: the one that is selected, or the one of an open database.
fn target_folder(workspace: &Workspace, window: &Window, cx: &App) -> Option<VaultPath> {
    let target = workspace.target(window, cx)?;
    let files = workspace.vault().read(cx).files();
    if files.entry(&target).is_some_and(vault::Entry::is_folder) {
        return Some(target);
    }
    let folder = target.parent()?;
    (folder_note(&folder)? == target).then_some(folder)
}

fn ask_for_folder(workspace: &mut Workspace, cx: &mut Context<Workspace>) {
    let toast = Toast::new(ToastKind::Info, tr!("Select a folder in the files first"));
    workspace.show_toast(toast, cx);
}

fn folder_note(folder: &VaultPath) -> Option<VaultPath> {
    VaultPath::parse(&database_note_path(folder.as_str())).ok()
}

pub(crate) fn open_folder(
    workspace: &mut Workspace,
    folder: &VaultPath,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let location = Location::new(DatabasePage::ID, folder_note(folder), Value::Null);
    workspace.open(location, window, cx);
}

/// A database whose folder got another name: its settings are in a note with the old one.
fn detached_note(workspace: &Workspace, folder: &VaultPath, cx: &App) -> Option<VaultPath> {
    let index = LiveIndex::existing(workspace.vault(), cx)?.read(cx);
    let mut notes = index.snapshot()?.notes_in(folder);
    let note = notes
        .find(|file| is_row_path(file.path.as_str(), folder.as_str()) && is_database(file.note))?;
    Some(note.path.clone())
}

/// Gives a folder a folder note with one table, and shows it. A note that is there keeps its text.
pub(crate) fn convert_folder(
    workspace: &mut Workspace,
    folder: VaultPath,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let Some(note) = folder_note(&folder) else {
        return;
    };
    let vault = workspace.vault().clone();
    let is_there = vault.read(cx).files().entry(&note).is_some();
    if !is_there && let Some(detached) = detached_note(workspace, &folder, cx) {
        return workspace.move_file(detached, note, window, cx).detach();
    }
    let settings = |source: &str| -> Result<(Patch, ()), PatchError> {
        let changes = match DatabaseNote::read(source) {
            Some(_) => Vec::new(),
            None => vec![DatabaseConfig::default().change()],
        };
        Ok((patch_frontmatter(source, &changes)?, ()))
    };
    let written: Task<anyhow::Result<()>> = if is_there {
        cx.spawn(async move |_, cx| Ok(edit_note(&vault, &note, settings, cx).await?))
    } else {
        cx.spawn(async move |_, cx| {
            let (patch, ()) = settings("")?;
            let text = patch.apply("").into_bytes();
            let created = vault.update(cx, |vault, cx| vault.create_file(note, text, cx));
            created.await?;
            Ok(())
        })
    };
    cx.spawn_in(window, async move |workspace, cx| {
        let written = written.await;
        workspace
            .update_in(cx, |workspace, window, cx| match written {
                Ok(()) => open_folder(workspace, &folder, window, cx),
                Err(error) => {
                    workspace.report(
                        tr!("The folder was not turned into a database").as_str(),
                        &error,
                        cx,
                    );
                }
            })
            .ok();
    })
    .detach();
}

/// Asks first. The folder note goes too when nothing is left in it.
pub(crate) fn remove_views(folder: VaultPath, window: &mut Window, cx: &mut Context<Workspace>) {
    let alert = Alert {
        title: tr!("Turn back into a folder?").into(),
        message: tr!(
            "Views for “{name}” will be removed. Its notes stay where they are.",
            name = folder.name()
        )
        .into(),
        buttons: vec![
            AlertButton {
                label: tr!("Remove Views").into(),
                role: ButtonRole::Destructive,
            },
            AlertButton {
                label: tr!("Cancel").into(),
                role: ButtonRole::Cancel,
            },
        ],
    };
    let answer = show_alert(&alert, window, cx);
    cx.spawn(async move |workspace, cx| {
        if answer.await != Some(0) {
            return;
        }
        let Ok(vault) = workspace.read_with(cx, |workspace, _| workspace.vault().clone()) else {
            return;
        };
        if let Err(error) = remove_settings(&vault, &folder, cx).await {
            let report = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                workspace.report(tr!("The views were not removed").as_str(), &error, cx);
            };
            workspace.update(cx, report).ok();
        }
    })
    .detach();
}

async fn remove_settings(
    vault: &Entity<OpenVault>,
    folder: &VaultPath,
    cx: &mut AsyncApp,
) -> anyhow::Result<()> {
    let note = VaultPath::parse(&database_note_path(folder.as_str()))?;
    let remove = |source: &str| -> Result<(Patch, bool), PatchError> {
        let change = PropertyChange::Remove {
            key: DATABASE_KEY.to_owned(),
        };
        let patch = patch_frontmatter(source, &[change])?;
        let left = patch.apply(source);
        let has_properties = PropertyMap::read(&left)?.iter().next().is_some();
        let body = Frontmatter::read(&left).map_or(0, |frontmatter| frontmatter.range().end);
        let is_empty = !has_properties && left[body..].trim().is_empty();
        Ok((patch, is_empty))
    };
    if edit_note(vault, &note, remove, cx).await? {
        vault.update(cx, |vault, cx| vault.trash(note, cx)).await?;
    }
    Ok(())
}
