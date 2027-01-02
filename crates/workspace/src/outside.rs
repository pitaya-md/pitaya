//! Opens what a command line or the system names: a folder as a vault, a file in the vault that it is
//! in, and a text that is in no vault over the vault that is open.

use std::{
    collections::VecDeque,
    io,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use gpui::{App, AppContext as _, Global, Resource, Task, Window, WindowHandle};
use language::{Text, tr};
use note_text::FileLink;
use percent_encoding::percent_decode_str;
use ui::{Alert, AlertButton, ButtonRole, show_alert};
use url::Url;
use vault::{VaultInfo, VaultPath};

use crate::{
    note_view::is_text,
    outside_view::OutsideView,
    shell::{Shell, open_latest_vault, open_vault, shells},
};

/// What a path from outside of the app leads to.
pub(crate) enum Place {
    Folder(PathBuf),
    File {
        root: PathBuf,
        /// The one that a window has.
        real_root: PathBuf,
        path: VaultPath,
    },
    /// A text that is in no vault, without symbolic links.
    Outside(Arc<Path>),
    /// Any other file that is in no vault.
    Alone(PathBuf),
    Unreadable(PathBuf, io::Error),
}

impl Place {
    /// Blocks, so call it from a background task.
    fn of(path: PathBuf) -> Self {
        let found =
            std::path::absolute(&path).and_then(|path| Ok((std::fs::metadata(&path)?, path)));
        let (is_folder, path) = match found {
            Ok((metadata, path)) => (metadata.is_dir(), path),
            Err(error) => return Self::Unreadable(path, error),
        };
        if is_folder {
            return Self::Folder(path);
        }
        // A vault can be reached through a link, and then only the path as it was given is in it.
        let goes_up = path.components().any(|part| part == Component::ParentDir);
        let given = (!goes_up).then(|| in_nearest_vault(&path)).flatten();
        given
            .or_else(|| in_nearest_vault(&real(&path)?))
            .unwrap_or_else(|| {
                let real = dunce::canonicalize(&path).ok().filter(|real| shows(real));
                real.map_or(Self::Alone(path), |real| Self::Outside(real.into()))
            })
    }
}

fn shows(file: &Path) -> bool {
    let name = file.file_name().and_then(|name| name.to_str());
    name.is_some_and(|name| VaultPath::parse(name).is_ok_and(|name| is_text(&name)))
}

/// The same file with the real path of its folder.
fn real(path: &Path) -> Option<PathBuf> {
    let folder = dunce::canonicalize(path.parent()?).ok()?;
    Some(folder.join(path.file_name()?))
}

fn in_nearest_vault(file: &Path) -> Option<Place> {
    let mut folders = file.ancestors().skip(1);
    let root = folders.find(|folder| VaultInfo::is_in(folder))?;
    Some(Place::File {
        path: VaultPath::parse(file.strip_prefix(root).ok()?.to_str()?).ok()?,
        real_root: dunce::canonicalize(root).ok()?,
        root: root.to_owned(),
    })
}

/// Finds the file that a link in a file of no vault leads to. A link with only a name stays in the
/// folder, and no link starts at the root of a disk or on another computer.
pub(crate) fn find_linked(from: &Path, link: &FileLink) -> Option<Place> {
    let folder = from.parent()?;
    let found = match link {
        FileLink::Name(name) => {
            let mut parts = Path::new(name.trim()).components();
            if !matches!(
                (parts.next(), parts.next()),
                (Some(Component::Normal(_)), None)
            ) {
                return None;
            }
            near(folder, &format!("{}.md", name.trim())).or_else(|| near(folder, name.trim()))
        }
        FileLink::Path(path) => near(folder, path).or_else(|| near(folder, &format!("{path}.md"))),
    };
    Some(Place::of(found?))
}

/// Finds the picture that a file of no vault names: a web address, or a file near it.
pub(crate) fn find_image(from: &Path, destination: &str) -> Option<Resource> {
    if destination.contains("://") {
        return Some(Resource::Uri(destination.to_owned().into()));
    }
    let folder = from.parent()?;
    let decoded = percent_decode_str(destination).decode_utf8_lossy();
    let found = near(folder, destination).or_else(|| near(folder, &decoded))?;
    Some(Resource::Path(found.into()))
}

fn near(folder: &Path, path: &str) -> Option<PathBuf> {
    let path = Path::new(path);
    let is_absolute = |part| matches!(part, Component::Prefix(_) | Component::RootDir);
    if path.components().any(is_absolute) {
        return None;
    }
    let found = folder.join(path);
    found.is_file().then_some(found)
}

/// The file of a `file://` address, which is how systems name what the app should open.
pub fn file_of_address(address: &str) -> Option<PathBuf> {
    let url = Url::parse(address).ok()?;
    let is_file = url.scheme() == "file";
    is_file.then(|| url.to_file_path().ok()).flatten()
}

/// Opens folders as vaults, files in the nearest vault above them, and a text that is in no vault in
/// a tab that is only for now. It asks before a folder with another file in it becomes a vault, and
/// makes nothing for a path that does not exist.
pub fn open_from_outside(paths: Vec<PathBuf>, cx: &mut App) {
    let places = cx.background_spawn(async move {
        let places = paths.into_iter().map(Place::of);
        places.collect::<Vec<_>>()
    });
    cx.spawn(async move |cx| {
        let places = places.await;
        cx.update(|cx| open(places, cx));
    })
    .detach();
}

pub(crate) fn open(places: Vec<Place>, cx: &mut App) {
    let mut roots = Vec::new();
    for place in places {
        let root = match place {
            Place::Folder(root) => root,
            Place::File {
                root,
                real_root,
                path,
            } => {
                let wanted = &mut cx.default_global::<WantedFiles>().0;
                wanted.push((real_root, path));
                root
            }
            Place::Outside(file) => {
                let waiting = &mut cx.default_global::<WaitingTexts>().0;
                if !waiting.contains(&file) {
                    waiting.push(file);
                }
                continue;
            }
            Place::Alone(file) => {
                in_a_window(move |window, cx| offer_vault(&file, window, cx), cx);
                continue;
            }
            Place::Unreadable(path, error) => {
                log::warn!("{path:?} cannot be opened: {error}");
                in_a_window(move |window, cx| say_why(&path, &error, window, cx), cx);
                continue;
            }
        };
        if !roots.contains(&root) {
            roots.push(root);
        }
    }
    let is_opening = !roots.is_empty();
    for root in roots {
        open_vault(root, None, cx);
    }
    show_wanted(cx);
    if !is_opening {
        find_vault_for_texts(cx);
    }
}

/// Texts of no vault that came while no vault was open.
#[derive(Default)]
struct WaitingTexts(Vec<Arc<Path>>);

impl Global for WaitingTexts {}

pub(crate) fn has_waiting_texts(cx: &App) -> bool {
    let waiting = cx.try_global::<WaitingTexts>();
    waiting.is_some_and(|waiting| !waiting.0.is_empty())
}

/// Opens the latest vault when texts wait for one and none is on its way. Without any vault the texts
/// go on waiting, and the user hears of it.
pub(crate) fn find_vault_for_texts(cx: &mut App) {
    if has_waiting_texts(cx) && !open_latest_vault(cx) {
        say_that_texts_wait(cx);
    }
}

/// Call it when a vault cannot be opened.
pub(crate) fn say_that_texts_wait(cx: &mut App) {
    let is_coming = |shell: &WindowHandle<Shell>| {
        let shell = shell.read(cx);
        shell.is_ok_and(|shell| !shell.is_free())
    };
    if !has_waiting_texts(cx) || shells(cx).iter().any(is_coming) {
        return;
    }
    let waiting = &cx.global::<WaitingTexts>().0;
    let name = waiting.last().map(|file| name(file)).unwrap_or_default();
    let ask = move |window: &mut Window, cx: &mut App| {
        let alert = Alert {
            title: tr!("Open a vault to see “{name}”").into(),
            message: tr!("The file shows as soon as a vault is open. It stays where it is.").into(),
            buttons: vec![button(tr!("OK"), ButtonRole::Default)],
        };
        let answer = show_alert(&alert, window, cx);
        cx.spawn(async move |_| {
            answer.await;
        })
    };
    in_a_window(ask, cx);
}

/// Shows the waiting texts where they are open already, and otherwise in the window that the user
/// works in.
fn show_texts(cx: &mut App) {
    if !has_waiting_texts(cx) {
        return;
    }
    let active = cx.active_window().and_then(|window| window.downcast());
    let shells: Vec<WindowHandle<Shell>> = active.into_iter().chain(shells(cx)).collect();
    let has_vault = |shell: &&WindowHandle<Shell>| {
        let shell = shell.read(cx);
        shell.is_ok_and(|shell| shell.workspace().is_some())
    };
    let Some(target) = shells.iter().find(has_vault).copied() else {
        return;
    };
    for file in std::mem::take(&mut cx.default_global::<WaitingTexts>().0) {
        let is_shown = shells
            .iter()
            .any(|shell| show_text(*shell, &file, true, cx));
        if !is_shown {
            show_text(target, &file, false, cx);
        }
    }
}

fn show_text(
    shell: WindowHandle<Shell>,
    file: &Arc<Path>,
    only_its_tab: bool,
    cx: &mut App,
) -> bool {
    let shown = shell.update(cx, |shell, window, cx| {
        let Some(workspace) = shell.workspace().cloned() else {
            return false;
        };
        let is_shown = workspace.update(cx, |workspace, cx| {
            if only_its_tab {
                return workspace.show_tab_of(&OutsideView::location(file.clone()), window, cx);
            }
            workspace.open_outside(file.clone(), None, window, cx);
            true
        });
        if is_shown {
            window.activate_window();
        }
        is_shown
    });
    shown.unwrap_or_else(|error| {
        log::error!("the window for a file is gone: {error:#}");
        false
    })
}

/// Files whose vault is on its way, with its real folder.
#[derive(Default)]
struct WantedFiles(Vec<(PathBuf, VaultPath)>);

impl Global for WantedFiles {}

/// Shows the wanted files of the vaults that are open. It needs the windows, so call it outside of
/// the update of one.
pub(crate) fn show_wanted(cx: &mut App) {
    show_texts(cx);
    for (root, path) in take_wanted(|_| true, cx) {
        let shell = shells(cx).into_iter().find(|shell| {
            let shell = shell.read(cx);
            shell.is_ok_and(|shell| shell.root() == Some(&root) && shell.workspace().is_some())
        });
        let Some(shell) = shell else {
            cx.default_global::<WantedFiles>().0.push((root, path));
            continue;
        };
        let shown = shell.update(cx, |shell, window, cx| {
            if let Some(workspace) = shell.workspace().cloned() {
                workspace.update(cx, |workspace, cx| workspace.show_file(path, window, cx));
            }
        });
        if let Err(error) = shown {
            log::error!("the window for a file is gone: {error:#}");
        }
    }
}

/// Call it when a vault cannot be opened, so that its files do not come up much later.
pub(crate) fn forget_wanted(root: &Path, cx: &mut App) {
    take_wanted(|wanted| wanted == root, cx);
}

fn take_wanted(is_taken: impl Fn(&Path) -> bool, cx: &mut App) -> Vec<(PathBuf, VaultPath)> {
    let wanted = &mut cx.default_global::<WantedFiles>().0;
    wanted.extract_if(.., |(root, _)| is_taken(root)).collect()
}

type Ask = Box<dyn FnOnce(&mut Window, &mut App) -> Task<()>>;

/// Questions that no window has shown yet. They show one after the other, because a window has room
/// for one alert.
#[derive(Default)]
struct Waiting {
    questions: VecDeque<Ask>,
    is_asking: bool,
}

impl Global for Waiting {}

/// Runs `ask` in the window that the user works in, or in a new one when there is none.
fn in_a_window(ask: impl FnOnce(&mut Window, &mut App) -> Task<()> + 'static, cx: &mut App) {
    let waiting = cx.default_global::<Waiting>();
    waiting.questions.push_back(Box::new(ask));
    if !shells(cx).is_empty() {
        ask_waiting(cx);
    } else if cx.global::<Waiting>().questions.len() == 1 {
        Shell::open_window(None, None, cx);
    }
}

/// Call it when a window is made. The questions show after it.
pub(crate) fn ask_waiting(cx: &mut App) {
    let waiting = cx.default_global::<Waiting>();
    if waiting.questions.is_empty() || std::mem::replace(&mut waiting.is_asking, true) {
        return;
    }
    cx.spawn(async move |cx| {
        while let Some(answered) = cx.update(ask_next) {
            answered.await;
        }
        cx.update(|cx| cx.default_global::<Waiting>().is_asking = false);
    })
    .detach();
}

fn ask_next(cx: &mut App) -> Option<Task<()>> {
    let active = cx.active_window().and_then(|window| window.downcast());
    let shell = active.or_else(|| shells(cx).into_iter().next())?;
    let ask = cx.default_global::<Waiting>().questions.pop_front()?;
    let asked = shell.update(cx, |_: &mut Shell, window, cx| {
        window.activate_window();
        ask(window, cx)
    });
    asked
        .inspect_err(|error| log::error!("the window for a message is gone: {error:#}"))
        .ok()
}

fn name(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

fn button(label: Text, role: ButtonRole) -> AlertButton {
    AlertButton {
        label: label.into(),
        role,
    }
}

fn say_why(path: &Path, error: &io::Error, window: &mut Window, cx: &mut App) -> Task<()> {
    let message = match error.kind() {
        io::ErrorKind::NotFound => tr!("{path} does not exist.", path = path.display()),
        _ => format!("{}: {error}", path.display()),
    };
    let alert = Alert {
        title: tr!("“{name}” cannot be opened", name = name(path)).into(),
        message: message.into(),
        buttons: vec![button(tr!("OK"), ButtonRole::Cancel)],
    };
    let answer = show_alert(&alert, window, cx);
    cx.spawn(async move |_| {
        answer.await;
    })
}

/// To open a folder as a vault writes into it, so the user decides.
fn offer_vault(file: &Path, window: &mut Window, cx: &mut App) -> Task<()> {
    let Some(folder) = file.parent().map(Path::to_owned) else {
        return Task::ready(());
    };
    let alert = Alert {
        title: tr!("“{file}” is not in a vault", file = name(file)).into(),
        message: tr!(
            "Outside of a vault, Pitaya only opens text files. You can open the folder “{folder}” as one, \
             which adds a folder “.pitaya” to it.",
            folder = name(&folder)
        )
        .into(),
        buttons: vec![
            button(tr!("Open Folder as Vault"), ButtonRole::Default),
            button(tr!("Cancel"), ButtonRole::Cancel),
        ],
    };
    let answer = show_alert(&alert, window, cx);
    let file = file.to_owned();
    cx.spawn(async move |cx| {
        if answer.await != Some(0) {
            return;
        }
        let place = Place::File {
            real_root: dunce::canonicalize(&folder).unwrap_or_else(|_| folder.clone()),
            path: match VaultPath::parse(&name(&file)) {
                Ok(path) => path,
                Err(error) => return log::error!("{file:?} cannot be shown: {error}"),
            },
            root: folder,
        };
        cx.update(|cx| open(vec![place], cx));
    })
}
