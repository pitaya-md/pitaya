//! Chooses what stays on this computer, in a tree of the folders and files of the vault.

use std::{
    ops::{AddAssign, Range},
    sync::Arc,
};

use gpui::{
    AnyElement, App, AppContext, Context, DismissEvent, Entity, EventEmitter, FocusHandle,
    Focusable, InteractiveElement, IntoElement, ParentElement, Render, SharedString, Styled,
    Subscription, Task, Toggled, WeakEntity, Window, div, uniform_list,
};
use language::tr;
use onboarding::pieces::caution;
use rustc_hash::{FxHashMap, FxHashSet};
use settings_ui::open_dialog;
use sync::{SyncPreferences, SyncRules};
use ui::{Button, ControlSize, IconName, TextField, TextFieldEvent, ThemeContext, rems_from_px};
use vault::{Entry, Snapshot, VaultPath};
use workspace::note_title;

use crate::{
    VaultSync,
    dialog::{self, press, quiet_button},
    form::{button, space},
    tree_row::TreeRow,
};

const ROW: f32 = TreeRow::HEIGHT;
const PADDING: f32 = 4.;
const MOST_ROWS: usize = 10;
const MOST_FOUND: usize = 200;

/// How much of something there is, and how much of that stays here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Size {
    bytes: u64,
    files: usize,
    bytes_out: u64,
    files_out: usize,
}

impl AddAssign for Size {
    fn add_assign(&mut self, other: Self) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.bytes_out += other.bytes_out;
        self.files_out += other.files_out;
    }
}

type Sizes = FxHashMap<VaultPath, Size>;

/// The size of a file or folder. Those of all the folders in it go into `folders`.
fn measure(entry: &Entry, rules: &SyncRules, folders: &mut Sizes) -> Size {
    if let Some(stamp) = entry.stamp() {
        let is_out = rules.ignores_file(entry.path().as_str());
        return Size {
            bytes: stamp.size,
            files: 1,
            bytes_out: if is_out { stamp.size } else { 0 },
            files_out: usize::from(is_out),
        };
    }
    let mut size = Size::default();
    for child in entry.children() {
        size += measure(child, rules, folders);
    }
    folders.insert(entry.path().clone(), size);
    size
}

/// How many bytes of a vault sync.
pub(crate) fn synced_bytes(files: &Snapshot, preferences: &SyncPreferences) -> u64 {
    let rules = SyncRules::new(preferences.clone());
    let size = measure(files.root(), &rules, &mut Sizes::default());
    size.bytes - size.bytes_out
}

pub(crate) fn icon_of(entry: &Entry) -> IconName {
    match entry.is_folder() {
        true => IconName::Folder,
        false if entry.path().is_markdown() => IconName::FileText,
        false => IconName::File,
    }
}

pub(crate) fn name_of(path: &VaultPath) -> SharedString {
    match path.is_markdown() {
        true => note_title(path).to_owned().into(),
        false => path.name().to_owned().into(),
    }
}

/// What it is and where, such as `Note in Work`.
pub(crate) fn place_of(entry: &Entry) -> SharedString {
    let kind = match icon_of(entry) {
        IconName::Folder => tr!("Folder"),
        IconName::FileText => tr!("Note"),
        _ => tr!("File"),
    };
    match entry.path().as_str().rsplit_once('/') {
        Some((folder, _)) => tr!("{kind} in {folder}").into(),
        None => kind.into(),
    }
}

#[derive(Clone)]
enum Row {
    /// `depth` is how many folders hold it, and nothing in the results of a search.
    Entry { entry: Entry, depth: Option<usize> },
    /// Everything that a pattern names.
    Pattern(String),
}

pub(crate) struct ExcludeDialog {
    sync: WeakEntity<VaultSync>,
    files: Snapshot,
    before: Vec<String>,
    preferences: SyncPreferences,
    /// How many bytes the account still takes, when the vault did not fit.
    room: Option<u64>,
    query: Entity<TextField>,
    open_folders: FxHashSet<VaultPath>,
    rows: Arc<[Row]>,
    sizes: Option<Sizes>,
    measuring: Task<()>,
    _query_events: Subscription,
}

impl EventEmitter<DismissEvent> for ExcludeDialog {}

impl Focusable for ExcludeDialog {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl ExcludeDialog {
    /// `room` is how many bytes the vault may take, if the account has a limit that matters now.
    pub fn new(
        sync: WeakEntity<VaultSync>,
        room: Option<u64>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let known = sync.upgrade()?;
        let files = known.read(cx).local_files(cx)?;
        let preferences = known.read(cx).link()?.preferences.clone();
        let dialog = cx.new(|cx| {
            let query = cx.new(|cx| {
                TextField::search(tr!("Search"), window, cx)
                    .placeholder(tr!("Search, or *.mov for a type of file"))
            });
            let events = cx.subscribe(&query, |this: &mut Self, _, event, cx| {
                if *event == TextFieldEvent::Changed {
                    this.arrange(cx);
                }
            });
            let mut this = Self {
                sync,
                files,
                before: preferences.excluded_paths.clone(),
                preferences,
                room,
                query,
                open_folders: FxHashSet::default(),
                rows: Arc::default(),
                sizes: None,
                measuring: Task::ready(()),
                _query_events: events,
            };
            this.arrange(cx);
            this.measure(cx);
            this
        });
        Some(dialog)
    }

    pub fn show(dialog: Entity<Self>, window: &mut Window, cx: &mut App) {
        open_dialog(tr!("Exclude from Sync"), dialog, window, cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text(cx);
        let query = query.trim();
        let mut rows = Vec::new();
        if query.is_empty() {
            self.add_children(self.files.root(), 0, &mut rows);
        } else {
            if !query.contains(['*', '?']) {
                let query = query.to_lowercase();
                let found = self.files.entries();
                let found = found.filter(|entry| entry.name().to_lowercase().contains(&query));
                let found = found.map(|entry| Row::Entry {
                    entry: entry.clone(),
                    depth: None,
                });
                rows.extend(found.take(MOST_FOUND));
            }
            if rows.is_empty() {
                rows.extend(SyncPreferences::pattern_for(query).map(Row::Pattern));
            }
        }
        self.rows = rows.into();
        cx.notify();
    }

    fn add_children(&self, folder: &Entry, depth: usize, rows: &mut Vec<Row>) {
        for entry in folder.children() {
            rows.push(Row::Entry {
                entry: entry.clone(),
                depth: Some(depth),
            });
            if self.open_folders.contains(entry.path()) {
                self.add_children(entry, depth + 1, rows);
            }
        }
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let files = self.files.clone();
        let rules = SyncRules::new(self.preferences.clone());
        let sizes = cx.background_spawn(async move {
            let mut sizes = Sizes::default();
            measure(files.root(), &rules, &mut sizes);
            sizes
        });
        self.measuring = cx.spawn(async move |this, cx| {
            let sizes = sizes.await;
            this.update(cx, |this, cx| {
                this.sizes = Some(sizes);
                cx.notify();
            })
            .ok();
        });
    }

    fn change(&mut self, change: impl FnOnce(&mut SyncPreferences), cx: &mut Context<Self>) {
        change(&mut self.preferences);
        self.measure(cx);
        cx.notify();
    }

    fn toggle_folder(&mut self, path: &VaultPath, cx: &mut Context<Self>) {
        if !self.open_folders.remove(path) {
            self.open_folders.insert(path.clone());
        }
        self.arrange(cx);
    }

    fn save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let chosen = self.preferences.excluded_paths.clone();
        self.sync
            .update(cx, |sync, cx| {
                let Some(link) = sync.link() else { return };
                let mut preferences = link.preferences.clone();
                preferences.excluded_paths = chosen;
                sync.set_preferences(preferences, cx);
            })
            .ok();
        cx.emit(DismissEvent);
    }

    /// Why the person cannot take this out of what is excluded with its own checkbox.
    fn other_reason(&self, path: &VaultPath) -> Option<SharedString> {
        let mut without = self.preferences.clone();
        without.include(path.as_str());
        let rules = SyncRules::new(without.clone());
        if !rules.excludes_path(path.as_str()) {
            let is_image = rules.ignores_file(path.as_str());
            return is_image.then(|| tr!("Images are off").into());
        }
        let is_reason = |pattern: &&String| {
            let alone = SyncPreferences {
                excluded_paths: vec![(*pattern).clone()],
                ..SyncPreferences::default()
            };
            SyncRules::new(alone).excludes_path(path.as_str())
        };
        let reason = without.excluded_paths.iter().rfind(is_reason)?;
        Some(match SyncPreferences::path_in(reason) {
            Some(folder) => tr!("In {folder}").into(),
            None => reason.clone().into(),
        })
    }

    fn entry(&self, entry: &Entry, depth: Option<usize>, cx: &Context<Self>) -> AnyElement {
        let path = entry.path();
        let size = match entry.stamp() {
            Some(stamp) => Some(Size {
                bytes: stamp.size,
                ..Size::default()
            }),
            None => self
                .sizes
                .as_ref()
                .and_then(|sizes| sizes.get(path).copied()),
        };
        let rules = SyncRules::new(self.preferences.clone());
        let is_out = match entry.is_folder() {
            true => rules.excludes_path(path.as_str()),
            false => rules.ignores_file(path.as_str()),
        };
        let has_out = size.is_some_and(|size| size.files_out > 0);
        let state = match (is_out, has_out) {
            (true, _) => Toggled::True,
            (false, true) => Toggled::Mixed,
            (false, false) => Toggled::False,
        };
        let reason = is_out.then(|| self.other_reason(path)).flatten();
        let end = match (&reason, depth) {
            (Some(reason), _) => Some(reason.clone()),
            (None, None) => Some(place_of(entry)),
            (None, Some(_)) => size.map(|size| space(size.bytes).into()),
        };
        let toggled = (path.clone(), entry.is_folder());
        let toggle = move |this: &mut Self, cx: &mut Context<Self>| {
            let (path, is_folder) = &toggled;
            this.change(
                |all| match is_out {
                    true => all.include(path.as_str()),
                    false => all.exclude(path.as_str(), *is_folder),
                },
                cx,
            );
        };
        let mut top = self.files.root().children().iter();
        let has_arrows = depth.is_some() && top.any(Entry::is_folder);
        let arrow = has_arrows.then(|| {
            let place = div().w(rems_from_px(TreeRow::ARROW)).flex_none();
            if entry.children().is_empty() {
                return place;
            }
            let is_open = self.open_folders.contains(path);
            let name = entry.name();
            let (icon, does) = match is_open {
                true => (IconName::DisclosureDown, tr!("Close {name}")),
                false => (IconName::DisclosureRight, tr!("Open {name}")),
            };
            let id = format!("sync.open-{path}");
            let toggled = path.clone();
            let arrow = Button::icon_only(id.clone(), icon, does)
                .size(ControlSize::Small)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.toggle_folder(&toggled, cx);
                }));
            place.debug_selector(move || id).child(arrow)
        });
        TreeRow {
            id: format!("sync.out-{path}"),
            label: name_of(path),
            icon: icon_of(entry),
            state,
            is_locked: reason.is_some(),
            depth: depth.unwrap_or_default(),
            arrow,
            end,
        }
        .draw(press(cx, move |this, _, cx| toggle(this, cx)), cx)
    }

    fn pattern(&self, pattern: &str, cx: &Context<Self>) -> AnyElement {
        let is_on = |all: &SyncPreferences| all.excluded_paths.iter().any(|known| known == pattern);
        let label = match SyncPreferences::path_in(pattern) {
            Some(path) => tr!("“{path}”, once it exists"),
            None => match pattern.strip_prefix('!') {
                Some(name) => tr!("“{name}” syncs even if something above excludes it"),
                None => tr!("Everything named “{pattern}”"),
            },
        };
        let toggled = pattern.to_owned();
        let toggle = move |this: &mut Self, cx: &mut Context<Self>| {
            this.change(
                |all| {
                    let count = all.excluded_paths.len();
                    all.excluded_paths.retain(|known| *known != toggled);
                    if all.excluded_paths.len() == count {
                        all.excluded_paths.push(toggled.clone());
                    }
                },
                cx,
            );
        };
        TreeRow {
            id: "sync.out-pattern".to_owned(),
            label: label.into(),
            icon: IconName::ListFilter,
            state: is_on(&self.preferences).into(),
            is_locked: false,
            depth: 0,
            arrow: None,
            end: (!pattern.starts_with('!')).then(|| tr!("Also what comes later").into()),
        }
        .draw(press(cx, move |this, _, cx| toggle(this, cx)), cx)
    }

    fn visible_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = self.rows.clone();
        let rows = rows.get(range).unwrap_or_default().iter();
        rows.map(|row| match row {
            Row::Entry { entry, depth } => self.entry(entry, *depth, cx),
            Row::Pattern(pattern) => self.pattern(pattern, cx),
        })
        .collect()
    }

    /// What syncs and what stays, and whether that fits.
    fn summary(&self) -> Option<(String, bool)> {
        let size = *self.sizes.as_ref()?.get(self.files.root().path())?;
        let synced = size.bytes - size.bytes_out;
        Some(match self.room {
            Some(room) if synced > room => (
                tr!(
                    "Still {space} too much for the account.",
                    space = space(synced - room)
                ),
                true,
            ),
            Some(room) => (
                tr!(
                    "It fits now: {synced} of {room}.",
                    synced = space(synced),
                    room = space(room)
                ),
                false,
            ),
            None if size.files_out == 0 => (
                tr!("Everything syncs, {synced}.", synced = space(synced)),
                false,
            ),
            None => (
                tr!(
                    "{space} stay here, {synced} sync.",
                    space = space(size.bytes_out),
                    synced = space(synced)
                ),
                false,
            ),
        })
    }
}

impl Render for ExcludeDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &cx.theme().colors;
        let is_changed = self.preferences.excluded_paths != self.before;
        let is_added = || {
            let mut chosen = self.preferences.excluded_paths.iter();
            chosen.any(|pattern| !self.before.contains(pattern))
        };
        let is_linked = self
            .sync
            .upgrade()
            .is_some_and(|sync| sync.read(cx).is_linked());
        let kept = (is_linked && is_added()).then(|| {
            dialog::note(
                tr!("What is on the server already stays there and on your other devices."),
                cx,
            )
        });
        let height = rems_from_px(ROW * MOST_ROWS as f32 + PADDING * 2.);
        let list = match self.rows.is_empty() {
            true => dialog::note(tr!("Nothing in the vault has this name."), cx)
                .h(height)
                .p(rems_from_px(10.))
                .into_any_element(),
            false => uniform_list(
                "sync.out-rows",
                self.rows.len(),
                cx.processor(Self::visible_rows),
            )
            .h(height)
            .py(rems_from_px(PADDING))
            .into_any_element(),
        };
        let list = div()
            .rounded(rems_from_px(8.))
            .border_1()
            .border_color(colors.settings_group_border)
            .bg(colors.settings_group)
            .overflow_hidden()
            .child(list);
        let summary = self
            .summary()
            .map(|(words, is_too_much)| match is_too_much {
                true => caution(words, cx).mt_0(),
                false => dialog::note(words, cx),
            });
        let query = div()
            .debug_selector(|| "sync.out-search".to_owned())
            .child(self.query.clone());
        let cancel = press(cx, |_: &mut Self, _, cx| cx.emit(DismissEvent));
        let save = press(cx, Self::save);
        dialog::body(dialog::WIDTH)
            .child(dialog::header(tr!("Exclude from Sync"), cx))
            .child(dialog::note(
                tr!("What you mark stays only on this computer."),
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(rems_from_px(8.))
                    .child(query)
                    .child(list)
                    .children(summary)
                    .children(kept),
            )
            .child(dialog::buttons([
                quiet_button("sync.out-cancel", tr!("Cancel"), false, cancel),
                button("sync.out-save", tr!("Save"), true, !is_changed, save),
            ]))
    }
}
