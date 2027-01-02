//! Which folders an agent reaches, and the tree in which a person marks them.

use std::{ops::Range, sync::Arc};

use gpui::{
    AnyElement, App, AppContext, Context, Div, Entity, EventEmitter, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Toggled, Window, div,
    uniform_list,
};
use language::{Text, tr};
use memory::Reach;
use rustc_hash::{FxHashMap, FxHashSet};
use sync_ui::{TreeRow, dialog};
use ui::{
    Button, ControlSize, IconName, Label, TextField, TextFieldEvent, ThemeContext, rems_from_px,
};
use vault::{Entry, Snapshot, VaultPath};

const PADDING: f32 = 4.;
const MOST_ROWS: usize = 7;
const MOST_FOUND: usize = 200;

fn count_notes(
    entry: &Entry,
    memories: &VaultPath,
    notes: &mut FxHashMap<VaultPath, usize>,
) -> usize {
    if !entry.is_folder() {
        return usize::from(entry.path().is_markdown());
    }
    if entry.path() == memories {
        return 0;
    }
    let children = entry.children().iter();
    let count = children
        .map(|child| count_notes(child, memories, notes))
        .sum();
    notes.insert(entry.path().clone(), count);
    count
}

fn note_count(count: usize) -> String {
    tr!(count, one: "{count} note", other: "{count} notes")
}

#[derive(Clone)]
enum Row {
    All,
    Memories,
    /// Given once, and not in the vault any more.
    Gone(VaultPath),
    /// `depth` is nothing in the results of a search.
    Folder {
        entry: Entry,
        depth: Option<usize>,
    },
}

pub(crate) struct ReachChanged;

pub(crate) struct ReachTree {
    reach: Reach,
    files: Snapshot,
    memories: VaultPath,
    top: Vec<VaultPath>,
    notes: FxHashMap<VaultPath, usize>,
    /// Whether the server of the vault knows all folders.
    offers_all: bool,
    query: Entity<TextField>,
    open_folders: FxHashSet<VaultPath>,
    rows: Arc<[Row]>,
    _query_events: Subscription,
}

impl EventEmitter<ReachChanged> for ReachTree {}

impl ReachTree {
    pub fn new(
        reach: Reach,
        files: Snapshot,
        memories: VaultPath,
        offers_all: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            TextField::search(tr!("Find a folder"), window, cx).placeholder(tr!("Find a folder"))
        });
        let events = cx.subscribe(&query, |this, _, event, cx| {
            if *event == TextFieldEvent::Changed {
                this.arrange(cx);
            }
        });
        let mut notes = FxHashMap::default();
        count_notes(files.root(), &memories, &mut notes);
        let mut this = Self {
            reach,
            top: Vec::new(),
            files,
            memories,
            notes,
            offers_all,
            query,
            open_folders: FxHashSet::default(),
            rows: Arc::default(),
            _query_events: events,
        };
        let top = this.folders_in(this.files.root());
        this.top = top.map(|entry| entry.path().clone()).collect();
        this.arrange(cx);
        this
    }

    pub fn reach(&self) -> &Reach {
        &self.reach
    }

    pub fn memories(&self) -> &VaultPath {
        &self.memories
    }

    /// The tree under its name, with what the choice comes to.
    pub fn part(tree: &Entity<Self>, cx: &App) -> Div {
        let (summary, is_doubtful) = tree.read(cx).summary();
        let summary = match is_doubtful {
            true => onboarding::pieces::caution(summary, cx).mt_0(),
            false => dialog::note(summary, cx),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(6.))
            .child(Label::new(tr!("Folders")))
            .child(tree.clone())
            .child(summary)
    }

    fn folders_in<'a>(&self, folder: &'a Entry) -> impl Iterator<Item = &'a Entry> + use<'a> {
        let memories = self.memories.clone();
        let children = folder.children().iter();
        children.filter(move |entry| {
            entry.is_folder() && !entry.path().is_config() && *entry.path() != memories
        })
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let query = self.query.read(cx).text(cx).trim().to_lowercase();
        let mut rows = Vec::new();
        if query.is_empty() {
            rows.extend(self.offers_all.then_some(Row::All));
            if let Reach::These(folders) = &self.reach {
                let gone = folders
                    .iter()
                    .filter(|path| !self.notes.contains_key(*path));
                rows.extend(gone.cloned().map(Row::Gone));
            }
            self.add_folders(self.files.root(), usize::from(self.offers_all), &mut rows);
            rows.push(Row::Memories);
        } else {
            let found = self.files.entries().filter(|entry| {
                self.notes.contains_key(entry.path())
                    && !entry.path().is_root()
                    && !entry.path().is_config()
                    && entry.name().to_lowercase().contains(&query)
            });
            let found = found.map(|entry| Row::Folder {
                entry: entry.clone(),
                depth: None,
            });
            rows.extend(found.take(MOST_FOUND));
        }
        self.rows = rows.into();
        cx.notify();
    }

    fn add_folders(&self, folder: &Entry, depth: usize, rows: &mut Vec<Row>) {
        for entry in self.folders_in(folder) {
            rows.push(Row::Folder {
                entry: entry.clone(),
                depth: Some(depth),
            });
            if self.open_folders.contains(entry.path()) {
                self.add_folders(entry, depth + 1, rows);
            }
        }
    }

    fn change(&mut self, change: impl FnOnce(&mut Reach, &[VaultPath]), cx: &mut Context<Self>) {
        change(&mut self.reach, &self.top);
        self.arrange(cx);
        cx.emit(ReachChanged);
    }

    fn count(&self, path: &VaultPath) -> usize {
        self.notes.get(path).copied().unwrap_or_default()
    }

    /// What the choice means, and whether the person should look at it again.
    fn summary(&self) -> (SharedString, bool) {
        let memories = &self.memories;
        let Reach::These(folders) = &self.reach else {
            let count = self.count(self.files.root().path());
            let text = tr!(
                count,
                one: "All {count} note, and what you add later.",
                other: "All {count} notes, and what you add later."
            );
            return (text.into(), false);
        };
        if folders.is_empty() {
            return (tr!("No notes. It gets only “{memories}”.").into(), true);
        }
        let here = folders
            .iter()
            .filter(|path| self.files.entry(path).is_some());
        let count = here.clone().count();
        let notes = note_count(here.map(|path| self.count(path)).sum());
        let all = self.top.iter().all(|path| self.reach.covers(path));
        let text = match all {
            true => tr!(
                count,
                one: "{notes} in {count} folder. Not notes outside folders, nor folders you add \
                      later.",
                other: "{notes} in {count} folders. Not notes outside folders, nor folders you \
                        add later."
            ),
            false => {
                tr!(count, one: "{notes} in {count} folder.", other: "{notes} in {count} folders.")
            }
        };
        (text.into(), false)
    }

    fn row(&self, row: &Row, cx: &Context<Self>) -> AnyElement {
        match row {
            Row::All => {
                let is_all = self.reach == Reach::All;
                TreeRow {
                    id: "agents.all-folders".to_owned(),
                    label: tr!("All Folders").into(),
                    icon: IconName::Book,
                    state: match &self.reach {
                        Reach::All => Toggled::True,
                        Reach::These(folders) if folders.is_empty() => Toggled::False,
                        Reach::These(_) => Toggled::Mixed,
                    },
                    is_locked: false,
                    depth: 0,
                    arrow: None,
                    end: Some(note_count(self.count(self.files.root().path())).into()),
                }
                .draw(
                    dialog::press(cx, move |this: &mut Self, _, cx| {
                        let to = match is_all {
                            true => Reach::These(Vec::new()),
                            false => Reach::All,
                        };
                        this.change(|reach, _| *reach = to, cx);
                    }),
                    cx,
                )
            }
            Row::Memories => TreeRow {
                id: "agents.memories".to_owned(),
                label: self.memories.to_string().into(),
                icon: IconName::Bulb,
                state: Toggled::True,
                is_locked: true,
                depth: usize::from(self.offers_all),
                arrow: Some(div().w(rems_from_px(TreeRow::ARROW)).flex_none()),
                end: Some(tr!("Always included").into()),
            }
            .draw(|_, _| {}, cx),
            Row::Gone(path) => {
                let taken = path.clone();
                TreeRow {
                    id: format!("agents.folder-{path}"),
                    label: path.to_string().into(),
                    icon: IconName::Folder,
                    state: Toggled::True,
                    is_locked: false,
                    depth: usize::from(self.offers_all),
                    arrow: Some(div().w(rems_from_px(TreeRow::ARROW)).flex_none()),
                    end: Some(tr!("Not in the vault").into()),
                }
                .draw(
                    dialog::press(cx, move |this: &mut Self, _, cx| {
                        this.change(|reach, top| reach.toggle(&taken, top), cx);
                    }),
                    cx,
                )
            }
            Row::Folder { entry, depth } => self.folder(entry, *depth, cx),
        }
    }

    fn folder(&self, entry: &Entry, depth: Option<usize>, cx: &Context<Self>) -> AnyElement {
        let path = entry.path();
        let state = match (self.reach.covers(path), self.reach.is_in_part(path)) {
            (true, _) => Toggled::True,
            (false, true) => Toggled::Mixed,
            (false, false) => Toggled::False,
        };
        let is_deep = path.components().count() > 1;
        let holder = match &self.reach {
            Reach::All => is_deep.then(|| tr!("In All Folders").into()),
            these => these.holder(path).map(|holder| tr!("In {holder}").into()),
        };
        let place = path.as_str().rsplit_once('/');
        let place = place.filter(|_| depth.is_none());
        let end = holder.clone().or_else(|| {
            Some(match place {
                Some((place, _)) => tr!("In {place}").into(),
                None => note_count(self.count(path)).into(),
            })
        });
        let arrow = depth.is_some().then(|| {
            let place = div().w(rems_from_px(TreeRow::ARROW)).flex_none();
            if self.folders_in(entry).next().is_none() {
                return place;
            }
            let folder = entry.name();
            let (icon, does) = match self.open_folders.contains(path) {
                true => (IconName::DisclosureDown, tr!("Close {folder}")),
                false => (IconName::DisclosureRight, tr!("Open {folder}")),
            };
            let opened = path.clone();
            let id = format!("agents.open-{path}");
            place.child(
                Button::icon_only(id, icon, does)
                    .size(ControlSize::Small)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.open_folders.remove(&opened) {
                            this.open_folders.insert(opened.clone());
                        }
                        this.arrange(cx);
                    })),
            )
        });
        let toggled = path.clone();
        TreeRow {
            id: format!("agents.folder-{path}"),
            label: entry.name().to_owned().into(),
            icon: IconName::Folder,
            state,
            is_locked: holder.is_some(),
            depth: depth.unwrap_or_default(),
            arrow,
            end,
        }
        .draw(
            dialog::press(cx, move |this: &mut Self, _, cx| {
                this.change(|reach, top| reach.toggle(&toggled, top), cx);
            }),
            cx,
        )
    }

    fn visible_rows(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = Arc::clone(&self.rows);
        let rows = rows.get(range).unwrap_or_default().iter();
        rows.map(|row| self.row(row, cx)).collect()
    }
}

impl Render for ReachTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = &cx.theme().colors;
        let height = rems_from_px(TreeRow::HEIGHT * MOST_ROWS as f32 + PADDING * 2.);
        let list = match self.rows.is_empty() {
            true => dialog::note(tr!("No folder has this name."), cx)
                .h(height)
                .p(rems_from_px(10.))
                .into_any_element(),
            false => uniform_list(
                "agents.folders",
                self.rows.len(),
                cx.processor(Self::visible_rows),
            )
            .h(height)
            .py(rems_from_px(PADDING))
            .into_any_element(),
        };
        div()
            .flex()
            .flex_col()
            .gap(rems_from_px(8.))
            .child(
                div()
                    .debug_selector(|| "agents.find-folder".to_owned())
                    .child(self.query.clone()),
            )
            .child(
                div()
                    .rounded(rems_from_px(8.))
                    .border_1()
                    .border_color(colors.settings_group_border)
                    .bg(colors.settings_group)
                    .overflow_hidden()
                    .child(list),
            )
    }
}

/// A name and the control that sets it.
pub(crate) fn line(title: Text, control: Div) -> Div {
    let line = div().flex().items_center().gap(rems_from_px(12.));
    line.child(div().flex_1().child(Label::new(title)))
        .child(control.flex_none())
}
