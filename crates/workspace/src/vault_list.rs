//! The list of vaults on the Vaults page of the settings, and what a person asks for there.

use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui::{App, AppContext, PathPromptOptions, SharedString, Task};
use language::tr;
use settings_ui::{KnownVault, KnownVaults, VaultRequest};
use thiserror::Error;
use vault::VaultInfo;

use crate::{
    app_state::{AppState, AppStore},
    shell::{ask_for_new_folder, choose_vault, open_vault},
};

/// Keeps the page up to date, and does what the user asks for there.
pub(crate) fn follow(cx: &mut App) {
    KnownVaults::init(
        |request, cx| match request {
            VaultRequest::Open(path) => cx.defer(|cx| open_vault(path, None, cx)),
            VaultRequest::Reveal(path) => cx.reveal_path(&path),
            VaultRequest::Forget(path) => AppStore::forget_vault(&path, cx),
            VaultRequest::Locate(path) => locate(path, cx),
            VaultRequest::Add => choose_vault(cx),
            VaultRequest::Create => ask_for_new_folder(cx),
        },
        cx,
    );
    let mut shown = known_vaults(AppStore::state(cx));
    KnownVaults::set(shown.clone(), cx);
    cx.observe_global::<AppStore>(move |cx| {
        let vaults = known_vaults(AppStore::state(cx));
        if shown != vaults {
            shown.clone_from(&vaults);
            KnownVaults::set(vaults, cx);
        }
    })
    .detach();
    learn_ids(cx);
}

fn known_vaults(state: &AppState) -> Vec<KnownVault> {
    let vaults = state.vaults.iter().map(|vault| KnownVault {
        path: vault.path.clone(),
        is_open: is_open(&vault.path, state),
    });
    vaults.collect()
}

/// A window keeps the folder that it opened, whatever the list says.
fn is_open(path: &Path, state: &AppState) -> bool {
    state.windows.iter().any(|window| window.vault == path)
}

/// Vaults from before the list kept their ids get them now, while their folders are still there.
fn learn_ids(cx: &mut App) {
    let vaults = AppStore::state(cx).vaults.iter();
    let unknown = vaults.filter(|vault| vault.id.is_none());
    let unknown: Vec<PathBuf> = unknown.map(|vault| vault.path.clone()).collect();
    if unknown.is_empty() {
        return;
    }
    let ids = cx.background_spawn(async move {
        let ids = unknown.into_iter().filter_map(|path| {
            let info = VaultInfo::of_folder(&path);
            let info = info.inspect_err(|error| log::warn!("{}: {error}", path.display()));
            Some((path, info.ok()??.id))
        });
        ids.collect::<Vec<_>>()
    });
    cx.spawn(async move |cx| {
        let ids = ids.await;
        cx.update(|cx| AppStore::set_vault_ids(&ids, cx));
    })
    .detach();
}

#[derive(Debug, Error)]
pub(crate) enum LocateError {
    #[error("{}", tr!("Pitaya cannot tell which folder was this vault. Choose Open Folder… \
                       instead."))]
    UnknownId,
    #[error("{}", tr!("“{name}” is not a vault.", name = .0))]
    NotAVault(String),
    #[error("{}", tr!("“{name}” is another vault. Choose Open Folder… to open it.", name = .0))]
    OtherVault(String),
    #[error("{}", tr!("This vault is open. Close its window first."))]
    IsOpen,
    #[error("{}", tr!("The folder cannot be read: {error}", error = .0))]
    Vault(#[from] vault::Error),
}

/// A folder brings its own sync settings, so only the same vault may take the place of the one that
/// is gone. Its id tells, and never its name.
fn check(folder: &Path, id: Option<&str>) -> Result<(), LocateError> {
    let id = id.ok_or(LocateError::UnknownId)?;
    let name = || {
        let name = folder.file_name().unwrap_or(folder.as_os_str());
        name.to_string_lossy().into_owned()
    };
    match VaultInfo::of_folder(folder)? {
        None => Err(LocateError::NotAVault(name())),
        Some(info) if info.id != id => Err(LocateError::OtherVault(name())),
        Some(_) => Ok(()),
    }
}

/// Whether a folder has more than the hidden files of the app.
fn has_files(folder: &Path) -> bool {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.file_name())
        .any(|name| !name.to_string_lossy().starts_with('.'))
}

/// Asks the user where the folder of a vault is now. `None` when they choose nothing.
pub(crate) fn ask_where(path: &Path, cx: &mut App) -> Task<Option<Result<PathBuf, LocateError>>> {
    let mut vaults = AppStore::state(cx).vaults.iter();
    let id = vaults.find(|vault| vault.path == path);
    let id = id.and_then(|vault| vault.id.clone());
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(tr!("Locate Vault").into()),
    });
    cx.spawn(async move |cx| {
        let Ok(Ok(Some(chosen))) = chosen.await else {
            return None;
        };
        let folder = chosen.into_iter().next()?;
        let checked = cx.background_spawn(async move {
            let folder = dunce::canonicalize(&folder).unwrap_or(folder);
            check(&folder, id.as_deref())?;
            Ok(folder)
        });
        Some(checked.await)
    })
}

/// Lets the user say where the folder of a vault without a window is now.
fn locate(path: PathBuf, cx: &mut App) {
    KnownVaults::report(&path, None, cx);
    let located = ask_where(&path, cx);
    cx.spawn(async move |cx| {
        let Some(located) = located.await else {
            return;
        };
        let old = path.clone();
        // An earlier version of the app went on in the old folder after the move.
        let has_rest = cx.background_spawn(async move { has_files(&old) }).await;
        cx.update(|cx| {
            let located = if is_open(&path, AppStore::state(cx)) {
                Err(LocateError::IsOpen)
            } else {
                located
            };
            match located {
                Ok(folder) => {
                    AppStore::move_vault(&path, &folder, cx);
                    let rest = has_rest.then(|| {
                        let old = path.display();
                        SharedString::from(tr!("Files from after the move are still in {old}"))
                    });
                    KnownVaults::report(&folder, rest, cx);
                }
                Err(error) => {
                    KnownVaults::report(&path, Some(error.to_string().into()), cx);
                }
            }
        });
    })
    .detach();
}
