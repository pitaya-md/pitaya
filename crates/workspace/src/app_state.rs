use std::{
    cmp::Ordering,
    fs, io,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use gpui::{App, AppContext, Bounds, Global, Pixels, Task, WindowBounds, point, px, size};
use search::Note;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use vault::compare_names;

const MOST_VAULTS: usize = 20;
/// Two rows of the picker.
const MOST_RECENT_EMOJI: usize = 18;

/// What the app itself remembers: the vaults the user opened, and the windows of the last time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppState {
    /// The latest first.
    pub vaults: Vec<RecentVault>,
    pub windows: Vec<WindowState>,
    /// What this computer is called in notes that say who wrote them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(skip_serializing_if = "SearchOrder::is_default")]
    pub search_order: SearchOrder,
    /// The emoji that the user picked, the latest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent_emoji: Vec<String>,
}

/// How the search of a vault sorts the notes it finds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SearchOrder {
    #[default]
    BestMatch,
    NewestFirst,
    OldestFirst,
    Name,
}

impl SearchOrder {
    pub(crate) const ALL: [Self; 4] = [
        Self::BestMatch,
        Self::NewestFirst,
        Self::OldestFirst,
        Self::Name,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::BestMatch => "Best Match",
            Self::NewestFirst => "Newest First",
            Self::OldestFirst => "Oldest First",
            Self::Name => "Name",
        }
    }

    pub(crate) fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn compare(self, left: &Note, right: &Note) -> Ordering {
        match self {
            Self::BestMatch => Ordering::Equal,
            Self::NewestFirst => right.modified.cmp(&left.modified),
            Self::OldestFirst => left.modified.cmp(&right.modified),
            Self::Name => compare_names(left.title(), right.title()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecentVault {
    pub path: PathBuf,
    /// The one in its `vault.json`, which tells whether a folder is this vault after a move.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub opened: u64,
    /// The reminders that come next, for the time when the vault is not open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reminders: Option<serde_json::Value>,
    /// What this person may change there, as sync heard it last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<serde_json::Value>,
    /// Whether this person may change everything there, so that the app can do it without opening
    /// the vault.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_full_access: bool,
    /// What this person chose for the graph of its notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph: Option<serde_json::Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub vault: PathBuf,
    #[serde(default)]
    pub place: Option<WindowPlace>,
}

/// Where a window is when it is neither maximized nor in full screen.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowPlace {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub kind: WindowKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowKind {
    Windowed,
    Maximized,
    Fullscreen,
}

impl From<WindowBounds> for WindowPlace {
    fn from(bounds: WindowBounds) -> Self {
        let (kind, bounds) = match bounds {
            WindowBounds::Windowed(bounds) => (WindowKind::Windowed, bounds),
            WindowBounds::Maximized(bounds) => (WindowKind::Maximized, bounds),
            WindowBounds::Fullscreen(bounds) => (WindowKind::Fullscreen, bounds),
        };
        Self {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            kind,
        }
    }
}

impl From<WindowPlace> for WindowBounds {
    fn from(place: WindowPlace) -> Self {
        let bounds: Bounds<Pixels> = Bounds::new(
            point(px(place.x), px(place.y)),
            size(px(place.width), px(place.height)),
        );
        match place.kind {
            WindowKind::Windowed => Self::Windowed(bounds),
            WindowKind::Maximized => Self::Maximized(bounds),
            WindowKind::Fullscreen => Self::Fullscreen(bounds),
        }
    }
}

/// The app's state and the file that keeps it.
pub struct AppStore {
    file: PathBuf,
    state: AppState,
    writer: Task<()>,
    is_finished: bool,
}

impl Global for AppStore {}

impl AppStore {
    /// Reads the state. A missing or damaged file starts with nothing.
    pub fn load(file: PathBuf) -> Self {
        let state = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                log::error!("{} is damaged: {error}", file.display());
                AppState::default()
            }),
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log::error!("could not read {}: {error}", file.display());
                }
                AppState::default()
            }
        };
        Self {
            file,
            state,
            writer: Task::ready(()),
            is_finished: false,
        }
    }

    /// Where the app keeps the texts that a vault could not take.
    pub(crate) fn held_texts(cx: &App) -> PathBuf {
        cx.global::<Self>().file.with_file_name("unsaved")
    }

    pub fn state(cx: &App) -> &AppState {
        &cx.global::<Self>().state
    }

    /// The id of this computer, made when it is first needed.
    pub fn device(cx: &mut App) -> String {
        if let Some(device) = &Self::state(cx).device {
            return device.clone();
        }
        let device = Uuid::new_v4().to_string();
        Self::update(cx, |state| state.device = Some(device.clone()));
        device
    }

    pub(crate) fn update(cx: &mut App, change: impl FnOnce(&mut AppState)) {
        let store = cx.global_mut::<Self>();
        if store.is_finished {
            return;
        }
        let before = store.state.clone();
        change(&mut store.state);
        if store.state == before {
            return;
        }
        let state = store.state.clone();
        let file = store.file.clone();
        let previous = std::mem::replace(&mut store.writer, Task::ready(()));
        let writer = cx.background_spawn(async move {
            previous.await;
            if let Err(error) = write(&file, &state) {
                log::error!("could not write {}: {error}", file.display());
            }
        });
        cx.global_mut::<Self>().writer = writer;
    }

    /// `asked` is what the vault was opened by. A link to its folder is no vault of its own.
    pub fn remember_vault(path: &Path, id: Option<String>, asked: &Path, cx: &mut App) {
        let opened = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        Self::update(cx, |state| {
            let is_it = |vault: &RecentVault| vault.path == path || vault.path == asked;
            let known = || state.vaults.iter().filter(|vault| is_it(vault));
            let id = id.or_else(|| known().find_map(|vault| vault.id.clone()));
            let reminders = known().find_map(|vault| vault.reminders.clone());
            let access = known().find_map(|vault| vault.access.clone());
            let has_full_access = known().next().is_some_and(|vault| vault.has_full_access);
            let graph = known().find_map(|vault| vault.graph.clone());
            state.vaults.retain(|vault| !is_it(vault));
            state.vaults.insert(
                0,
                RecentVault {
                    path: path.to_owned(),
                    id,
                    opened: opened.as_millis() as u64,
                    reminders,
                    access,
                    has_full_access,
                    graph,
                },
            );
            state.vaults.truncate(MOST_VAULTS);
        });
    }

    pub fn set_reminders(path: &Path, reminders: serde_json::Value, cx: &mut App) {
        Self::update(cx, |state| {
            let mut vaults = state.vaults.iter_mut();
            if let Some(vault) = vaults.find(|vault| vault.path == path) {
                vault.reminders = Some(reminders);
            }
        });
    }

    pub fn access(path: &Path, cx: &App) -> Option<serde_json::Value> {
        cx.global::<Self>().vault_at(path)?.access.clone()
    }

    /// Also for a process without windows, which only reads the state.
    pub fn vault_at(&self, path: &Path) -> Option<&RecentVault> {
        self.state.vaults.iter().find(|vault| vault.path == path)
    }

    pub fn set_access(path: &Path, access: Option<serde_json::Value>, cx: &mut App) {
        Self::update(cx, |state| {
            let mut vaults = state.vaults.iter_mut();
            if let Some(vault) = vaults.find(|vault| vault.path == path) {
                vault.access = access;
            }
        });
    }

    /// Whether this person could open and change everything in a vault when the app last knew.
    pub fn has_full_access(path: &Path, cx: &App) -> bool {
        let known = cx.global::<Self>().vault_at(path);
        known.is_some_and(|vault| vault.has_full_access)
    }

    pub fn graph(path: &Path, cx: &App) -> Option<serde_json::Value> {
        cx.global::<Self>().vault_at(path)?.graph.clone()
    }

    pub fn set_graph(path: &Path, graph: Option<serde_json::Value>, cx: &mut App) {
        Self::update(cx, |state| {
            let mut vaults = state.vaults.iter_mut();
            if let Some(vault) = vaults.find(|vault| vault.path == path) {
                vault.graph = graph;
            }
        });
    }

    pub fn set_full_access(path: &Path, has_full_access: bool, cx: &mut App) {
        let mut vaults = Self::state(cx).vaults.iter();
        let known = vaults.find(|vault| vault.path == path);
        if known.is_none_or(|vault| vault.has_full_access == has_full_access) {
            return;
        }
        Self::update(cx, |state| {
            let mut vaults = state.vaults.iter_mut();
            if let Some(vault) = vaults.find(|vault| vault.path == path) {
                vault.has_full_access = has_full_access;
            }
        });
    }

    pub(crate) fn remember_emoji(emoji: &str, cx: &mut App) {
        Self::update(cx, |state| {
            state.recent_emoji.retain(|known| known != emoji);
            state.recent_emoji.insert(0, emoji.to_owned());
            state.recent_emoji.truncate(MOST_RECENT_EMOJI);
        });
    }

    pub(crate) fn set_vault_ids(ids: &[(PathBuf, String)], cx: &mut App) {
        Self::update(cx, |state| {
            for vault in state.vaults.iter_mut().filter(|vault| vault.id.is_none()) {
                let known = ids.iter().find(|(path, _)| *path == vault.path);
                vault.id = known.map(|(_, id)| id.clone());
            }
        });
    }

    /// The folder of a vault is somewhere else now.
    pub(crate) fn move_vault(from: &Path, to: &Path, cx: &mut App) {
        Self::update(cx, |state| {
            state.vaults.retain(|vault| vault.path != to);
            let mut vaults = state.vaults.iter_mut();
            if let Some(vault) = vaults.find(|vault| vault.path == from) {
                vault.path = to.to_owned();
            }
        });
    }

    /// Takes a vault off the list. Its folder stays.
    pub(crate) fn forget_vault(path: &Path, cx: &mut App) {
        Self::update(cx, |state| state.vaults.retain(|vault| vault.path != path));
    }

    /// Writes what is not written yet. Nothing changes after this, so that the windows that go away
    /// at the end of the app come back at its next start.
    pub(crate) fn finish(cx: &mut App) -> Task<()> {
        let store = cx.global_mut::<Self>();
        store.is_finished = true;
        std::mem::replace(&mut store.writer, Task::ready(()))
    }
}

fn write(file: &Path, state: &AppState) -> io::Result<()> {
    let folder = file.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let staged = file.with_extension("json.new");
    fs::write(&staged, serde_json::to_vec_pretty(state)?)?;
    fs::rename(staged, file)
}
