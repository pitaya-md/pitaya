use std::{
    cmp::Reverse,
    time::{Duration, SystemTime},
};

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, FocusHandle, Focusable,
    IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Task, WeakEntity,
    Window, div,
};
use jiff::{Timestamp, tz::TimeZone};
use live_index::{Answered, IndexQuery, LiveIndex, title};
use notes_index::{Snapshot, TagNode};
use row_list::{Row, RowList, RowListEvent, RowPlace, RowTitle};
use serde_json::{Value, json};
use ui::{
    Button, ButtonVariant, IconName, Label, LabelSize, PopUpButton, Popover, Tone, rems_from_px,
};
use vault::VaultPath;
use workspace::{
    Item, ItemEvent, ItemKind, Location, NoteSpot, OpenItem, OpenVault, OpenVaultEvent, Workspace,
};

use crate::{
    age::age,
    tag_edit::renamed,
    tag_menu::tag_menu,
    vault_tags::{TagRenamed, VaultTags, dot},
};

const RECENT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const PAGE_WIDTH: f32 = 720.;
const MOST_OTHER_TAGS: usize = 4;

/// Shows the page of a tag. A pane has one, which goes from tag to tag.
pub fn open_tag(
    tag: &str,
    workspace: &mut Workspace,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let location = Location::new(TagPage::ID, None, json!({ "tag": tag }));
    workspace.open(location, window, cx);
    let item = workspace.pane().read(cx).active_item();
    if let Some(page) = item.and_then(|item| item.downcast::<TagPage>()) {
        page.update(cx, |page, cx| page.show(tag, None, cx));
    }
}

/// The notes with a tag, those that changed last first.
pub struct TagPage {
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    tag: String,
    /// The tag below it that the user chose.
    child: Option<String>,
    notes: Entity<IndexQuery<TagNotes>>,
    list: Entity<RowList<NoteRow>>,
    tags: Entity<VaultTags>,
    _subscriptions: [Subscription; 6],
}

#[derive(Clone, Debug, PartialEq)]
struct TagNotes {
    tag: String,
    /// How many notes have the tag or one below it.
    count: usize,
    children: Vec<(String, usize)>,
    rows: Vec<NoteRow>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum NoteRow {
    Title(&'static str),
    Note {
        path: VaultPath,
        /// Its folder, when it changed and its other tags.
        detail: SharedString,
    },
}

impl Row for NoteRow {
    type Key = VaultPath;

    fn key(&self) -> Option<VaultPath> {
        match self {
            Self::Title(_) => None,
            Self::Note { path, .. } => Some(path.clone()),
        }
    }

    fn view(&self, place: RowPlace<Self>, _: &mut Window, _: &mut App) -> AnyElement {
        match self {
            Self::Title(title) => RowTitle::new(*title).into_any_element(),
            Self::Note { path, detail } => {
                let row = place.list_row(title(path).to_owned());
                let row = row.detail(detail.clone(), Vec::new());
                NoteSpot::row(path.clone(), 0, row).into_any_element()
            }
        }
    }
}

impl TagNotes {
    fn read(notes: &Snapshot, files: &vault::Snapshot, tag: &str, child: Option<&str>) -> Self {
        let node = find(&notes.tag_tree().roots, tag);
        let children = node.map(|node| &*node.children).unwrap_or_default();
        let paths = notes.notes_with_tag(child.unwrap_or(tag)).into_iter();
        let mut paths: Vec<_> = paths
            .map(|path| {
                let stamp = files.entry(path).and_then(vault::Entry::stamp);
                let modified = stamp.map_or(SystemTime::UNIX_EPOCH, |stamp| stamp.modified);
                (modified, path)
            })
            .collect();
        paths.sort_by_key(|(modified, _)| Reverse(*modified));

        let (now, zone) = (Timestamp::now(), TimeZone::system());
        let recent = SystemTime::now().checked_sub(RECENT);
        let mut rows = Vec::with_capacity(paths.len() + 2);
        let mut last_title = None;
        for (modified, path) in paths {
            let title = match recent.is_none_or(|recent| modified >= recent) {
                true => "Recently edited",
                false => "Older",
            };
            if last_title.replace(title) != Some(title) {
                rows.push(NoteRow::Title(title));
            }
            let folder = path.parent().filter(|folder| !folder.is_root());
            let others = notes.note(path).into_iter().flat_map(|note| note.tags());
            let others = others.filter(|other| other.to_lowercase() != tag);
            let others: Vec<_> = others
                .take(MOST_OTHER_TAGS)
                .map(|other| format!("#{other}"))
                .collect();
            let folder = folder.map(|folder| folder.as_str().to_owned());
            let mut detail = vec![
                folder.unwrap_or_default(),
                age(modified, now, &zone),
                others.join(" "),
            ];
            detail.retain(|part| !part.is_empty());
            rows.push(NoteRow::Note {
                path: path.clone(),
                detail: detail.join(" · ").into(),
            });
        }
        let children = children.iter();
        Self {
            tag: tag.to_owned(),
            count: node.map_or(0, |node| node.count),
            children: children
                .map(|child| (child.tag.clone(), child.count))
                .collect(),
            rows,
        }
    }
}

fn find<'a>(nodes: &'a [TagNode], tag: &str) -> Option<&'a TagNode> {
    let node = nodes.iter().find(|node| {
        let rest = tag.strip_prefix(&*node.tag);
        rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })?;
    match node.tag == tag {
        true => Some(node),
        false => find(&node.children, tag),
    }
}

impl TagPage {
    pub const ID: &'static str = "tag";

    pub(crate) fn kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(request, window, cx))))
        };
        ItemKind::new(Self::ID, "Tag", open).icon(IconName::Tag)
    }

    fn new(request: OpenItem, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let text = |name: &str| location.state[name].as_str().map(str::to_owned);
        let (tag, child) = (text("tag").unwrap_or_default(), text("childTag"));
        let index = LiveIndex::of(&vault, cx);
        let tags = VaultTags::of(&vault, cx);
        let query = Self::query(&tag, child.as_deref(), &vault, cx);
        let notes = cx.new(|cx| IndexQuery::new(&index, query, cx));
        let list = cx.new(|cx| RowList::new("Notes with this tag", cx).with_details());
        Self {
            _subscriptions: [
                cx.observe(&notes, |_, _, cx| cx.notify()),
                cx.subscribe(&notes, |this, _, _: &Answered, cx| this.show_rows(cx)),
                cx.observe(&tags, |_, _, cx| cx.notify()),
                cx.subscribe(&tags, |this, _, renamed: &TagRenamed, cx| {
                    this.follow(renamed, cx);
                }),
                cx.subscribe(&vault, |this, _, event, cx| {
                    if matches!(event, OpenVaultEvent::FilesChanged) {
                        this.ask(cx);
                    }
                }),
                cx.subscribe_in(&list, window, |this, _, event, window, cx| {
                    if let RowListEvent::Opened(NoteRow::Note { path, .. }) = event {
                        this.open(path.clone(), window, cx);
                    }
                }),
            ],
            vault,
            workspace,
            tag,
            child,
            notes,
            list,
            tags,
        }
    }

    fn query(
        tag: &str,
        child: Option<&str>,
        vault: &Entity<OpenVault>,
        cx: &App,
    ) -> impl Fn(&Snapshot) -> TagNotes + Send + Sync + use<> {
        let files = vault.read(cx).files().clone();
        let (tag, child) = (tag.to_owned(), child.map(str::to_owned));
        move |notes| TagNotes::read(notes, &files, &tag, child.as_deref())
    }

    /// Goes to another tag, or to one of those below it with `child`.
    pub fn show(&mut self, tag: &str, child: Option<&str>, cx: &mut Context<Self>) {
        if self.tag == tag && self.child.as_deref() == child {
            return;
        }
        self.tag = tag.to_owned();
        self.child = child.map(str::to_owned);
        self.ask(cx);
        cx.emit(ItemEvent::Changed);
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    fn follow(&mut self, change: &TagRenamed, cx: &mut Context<Self>) {
        let new = |tag: &str| renamed(tag, &change.from, &change.to);
        let tag = new(&self.tag).unwrap_or_else(|| self.tag.clone());
        let child = self.child.clone();
        let child = child.map(|child| new(&child).unwrap_or(child));
        self.show(&tag, child.as_deref(), cx);
    }

    /// Opens a note after this update, because the pane looks at the page that it leaves.
    fn open(&self, note: VaultPath, window: &Window, cx: &mut Context<Self>) {
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| {
                    workspace.open_path(note, None, window, cx);
                })
                .ok();
        });
    }

    fn ask(&self, cx: &mut Context<Self>) {
        let query = Self::query(&self.tag, self.child.as_deref(), &self.vault, cx);
        self.notes.update(cx, |notes, cx| notes.ask(query, cx));
    }

    pub fn rows(&self, cx: &App) -> Vec<NoteRow> {
        self.list.read(cx).rows().to_vec()
    }

    fn show_rows(&self, cx: &mut Context<Self>) {
        let found = self.notes.read(cx).latest();
        if let Some(rows) = found.map(|found| found.rows.clone()) {
            self.list.update(cx, |list, cx| {
                list.set_rows(rows, "No note has this tag", cx);
            });
        }
    }

    fn actions(&self) -> Popover {
        let (tag, workspace) = (SharedString::from(self.tag.clone()), self.workspace.clone());
        let button = Button::icon_only("tag-actions", IconName::MoreHorizontal, "Tag Actions")
            .variant(ButtonVariant::Ghost);
        Popover::menu(button, move |menu, _, cx| {
            tag_menu(menu, &tag, &workspace, cx)
        })
    }

    /// Leaves only the notes of one of the tags below.
    fn filter(
        &self,
        count: usize,
        children: &[(String, usize)],
        cx: &Context<Self>,
    ) -> Option<PopUpButton> {
        if children.is_empty() {
            return None;
        }
        let labels = children
            .iter()
            .map(|(tag, count)| format!("#{tag} ({count})"));
        let labels: Vec<_> = std::iter::once(format!("All ({count})"))
            .chain(labels)
            .collect();
        let tags: Vec<_> = children.iter().map(|(tag, _)| tag.clone()).collect();
        let chosen = tags.iter().position(|tag| Some(tag) == self.child.as_ref());
        let chosen = chosen.map_or(0, |index| index + 1);
        let page = cx.weak_entity();
        let button = PopUpButton::new("child-tag", "Tag below this one", labels, chosen);
        Some(button.on_select(move |index, _, cx| {
            let child = index.checked_sub(1).and_then(|index| tags.get(index));
            page.update(cx, |page, cx| {
                let tag = page.tag.clone();
                page.show(&tag, child.map(String::as_str), cx);
            })
            .ok();
        }))
    }
}

impl EventEmitter<ItemEvent> for TagPage {}

impl Focusable for TagPage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }
}

impl Item for TagPage {
    fn title(&self, _: &App) -> SharedString {
        format!("#{}", self.tag).into()
    }

    fn state(&self, _: &App) -> Value {
        match &self.child {
            Some(child) => json!({ "tag": self.tag, "childTag": child }),
            None => json!({ "tag": self.tag }),
        }
    }
}

impl Render for TagPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.notes.update(cx, |notes, cx| notes.refresh(cx));
        let found = self.notes.read(cx).latest();
        let found = found.filter(|found| found.tag == self.tag);
        let count = found.map(|found| match found.count {
            1 => "1 note".to_owned(),
            count => format!("{count} notes"),
        });
        let filter = found.and_then(|found| self.filter(found.count, &found.children, cx));
        let color = self.tags.read(cx).color(&self.tag);
        let name = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(Label::new(format!("#{}", self.tag)).size(LabelSize::Large))
            .children(color.map(dot));
        let title = div()
            .flex_1()
            .min_w_0()
            .child(name)
            .child(Label::new(count.unwrap_or_default()).tone(Tone::Muted));
        let header = div()
            .flex()
            .items_center()
            .gap(rems_from_px(12.))
            .px(rems_from_px(10.))
            .child(title)
            .children(filter)
            .child(self.actions());
        let page = div()
            .flex()
            .flex_col()
            .gap(rems_from_px(12.))
            .size_full()
            .max_w(rems_from_px(PAGE_WIDTH))
            .px(rems_from_px(16.))
            .pt(rems_from_px(20.))
            .child(header)
            .child(div().flex_1().min_h_0().child(self.list.clone()));
        div().size_full().flex().justify_center().child(page)
    }
}
