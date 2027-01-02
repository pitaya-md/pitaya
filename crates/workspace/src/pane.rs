use std::{mem, path::Path, rc::Rc, sync::Arc, time::Duration};

use futures::FutureExt;
use gpui::{
    AnyView, App, Context, DragMoveEvent, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString, Size, Styled,
    Subscription, Task, WeakEntity, Window, div, prelude::FluentBuilder, px,
};
use jiff::Zoned;
use language::{Text, tr};
use ui::{
    Button, ButtonVariant, DraggedNode, IconName, KeybindingHint, Label, LabelSize, ListRow,
    RaisedTabs, TabBar, ThemeContext, Tone, rems_from_px,
};
use vault::VaultPath;

use crate::{
    actions::{
        CloseOtherTabs, CloseTab, CloseTabsToRight, CopyPath, MoveTabToNextPane, NewNote,
        OpenCommandPalette, OpenQuickSwitcher, Rename, RevealInFinder, SearchVault, SplitDown,
        SplitRight, TogglePinnedTab,
    },
    commands::Commands,
    drop_place::{DropMark, DropPlace, Edge},
    item::{ActiveItem, ItemEvent, ItemHandle, ItemKind, ItemKinds, Location, OpenItem, Reveal},
    look,
    note_hover::NoteSpot,
    note_view::{NoteView, title},
    open_vault::{OpenVault, moved_path},
    pane_tree::PaneId,
    registry::Registered,
    session::{NotePosition, PaneState, TabState, TabType},
    tab_menu,
    workspace_view::Workspace,
    workspace_view::top_bar::{Tabs, free_area, has_plain_page, top_bar},
};

/// How long a tab can show what it had before, while the next item loads.
const LONGEST_LEAVING: Duration = Duration::from_millis(200);

/// The space after the last tab, for the curve at the foot of the active one.
const AFTER_TABS: Pixels = px(8.);

/// A group of tabs, of which one shows.
pub struct Pane {
    id: PaneId,
    vault: Entity<OpenVault>,
    workspace: WeakEntity<Workspace>,
    tabs: Vec<Tab>,
    active: usize,
    /// The latest first. Tabs that never showed are not in it.
    recent: Vec<TabId>,
    /// Where the user drags a tab or a file over the content.
    drop_place: Option<DropPlace>,
    drop_mark: Option<DropMark>,
    focus: FocusHandle,
    _subscriptions: [Subscription; 3],
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TabId(Arc<str>);

impl TabId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Where an item shows that has no tab yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenIn {
    /// In place of what the active tab shows, unless that tab is pinned.
    ActiveTab,
    NewTab,
}

/// What a tab is while the user drags it.
#[derive(Clone, Debug)]
pub struct DraggedTab {
    pub pane: PaneId,
    pub tab: TabId,
}

pub(crate) struct Tab {
    id: TabId,
    /// The state in it is that of the last time, while there is an item.
    location: Location,
    /// What the session file says about the tab.
    stored: TabState,
    /// What to show once the item is there.
    reveal: Option<Reveal>,
    content: Content,
    leaving: Option<Leaving>,
}

/// What a tab showed before. It stays in view while the next item loads, so that the tab is not empty
/// for a moment, and takes no keys and no clicks.
struct Leaving {
    view: AnyView,
    _end: Task<()>,
}

enum Content {
    /// Not opened yet. A tab loads when it shows for the first time.
    Asleep,
    /// Nothing in the app shows this, because it comes from a plugin that is off, or from an app
    /// that has more views.
    Missing,
    Loading {
        kind: Rc<ItemKind>,
        _task: Task<()>,
    },
    Loaded {
        kind: Rc<ItemKind>,
        item: Box<dyn ItemHandle>,
        _events: Subscription,
    },
    Failed {
        kind: Rc<ItemKind>,
        error: SharedString,
    },
}

#[derive(Clone, Debug)]
pub enum PaneEvent {
    Focused,
    CloseRequested(TabId),
    /// A tab of this or another pane was dropped before the tab at `place`.
    TabDropped {
        dragged: DraggedTab,
        place: usize,
    },
    /// A tab was dropped at an edge, where it gets a pane of its own.
    TabDroppedAt {
        dragged: DraggedTab,
        edge: Edge,
    },
    /// A file was dropped here, or at an edge.
    FileDropped {
        path: VaultPath,
        edge: Option<Edge>,
    },
    /// Another tab shows.
    Activated,
    /// The item of the active tab loaded, went away or has another title.
    ItemChanged,
    /// The user moved around in an item, or tabs came, went or changed places.
    Changed,
}

impl EventEmitter<PaneEvent> for Pane {}

impl Pane {
    pub(crate) fn new(
        id: PaneId,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let subscriptions = [
            cx.on_focus_in(&focus, window, |_, _, cx| cx.emit(PaneEvent::Focused)),
            // A click next to the note, such as on the tabs, leaves the keyboard with the note.
            cx.on_focus(&focus, window, |this, window, cx| {
                window.focus(&this.focus_handle(cx), cx);
            }),
            cx.observe_global_in::<ItemKinds>(window, Self::follow_kinds),
        ];
        Self {
            _subscriptions: subscriptions,
            id,
            vault,
            workspace,
            tabs: Vec::new(),
            active: 0,
            recent: Vec::new(),
            drop_place: None,
            drop_mark: None,
            focus,
        }
    }

    pub(crate) fn restore(
        id: PaneId,
        state: PaneState,
        vault: Entity<OpenVault>,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut pane = Self::new(id, vault, workspace, window, cx);
        let open = pane.vault.read(cx);
        let root = open.vault().location().to_owned();
        for stored in state.tabs {
            let path = stored.vault_path(&root, open.files());
            let location = match (stored.tab_type.clone(), path) {
                (TabType::File, None) => continue,
                (_, Some(path)) if !open.files().contains(&path) => continue,
                (TabType::File, Some(path)) => {
                    let kind = ItemKinds::for_text(&path, cx).map(|kind| kind.id().clone());
                    let kind = kind.unwrap_or_else(|| NoteView::KIND.into());
                    Location::new(kind, Some(path), stored.position.clone().into())
                }
                (TabType::View, path) => {
                    let kind = stored.view_id.clone().unwrap_or_default();
                    let state = stored.view_state.clone().unwrap_or_default();
                    Location::new(kind, path, state)
                }
            };
            if state.active_tab_id.as_ref() == Some(&stored.id) {
                pane.active = pane.tabs.len();
            }
            pane.tabs.push(Tab::restored(location, stored));
        }
        pane
    }

    pub(crate) fn state(&self, cx: &App) -> PaneState {
        let root = self.vault.read(cx).vault().location();
        let kept = self.tabs.iter().filter(|tab| !tab.is_temporary(cx));
        let kept: Vec<_> = kept.collect();
        let is_kept = |id: &TabId| kept.iter().any(|tab| tab.id == *id);
        let last_used = self.active_tab_id().into_iter().chain(&self.recent);
        let active = last_used.into_iter().find(|id| is_kept(id));
        let active = active.or_else(|| Some(&kept.first()?.id));
        let tabs = kept.iter();
        let tabs = tabs.map(|tab| tab.state(root, active == Some(&tab.id), cx));
        PaneState {
            id: Some(self.id.clone()),
            tabs: tabs.collect(),
            active_tab_id: active.map(|id| id.0.clone()),
        }
    }

    pub fn id(&self) -> &PaneId {
        &self.id
    }

    pub fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// The files and folders that tabs are about.
    pub fn paths(&self) -> impl Iterator<Item = &VaultPath> {
        self.tabs
            .iter()
            .filter_map(|tab| tab.location.path.as_ref())
    }

    pub(crate) fn has(&self, location: &Location) -> bool {
        self.position_of(location).is_some()
    }

    fn position_of(&self, location: &Location) -> Option<usize> {
        let mut tabs = self.tabs.iter();
        tabs.position(|tab| tab.location.is_same_item(location))
    }

    pub(crate) fn tab_of(&self, location: &Location) -> Option<TabId> {
        Some(self.tabs[self.position_of(location)?].id.clone())
    }

    pub fn tab_ids(&self) -> impl Iterator<Item = &TabId> {
        self.tabs.iter().map(|tab| &tab.id)
    }

    pub(crate) fn active_tab(&self) -> Option<&Tab> {
        self.tabs.get(self.active)
    }

    pub(crate) fn active_index(&self) -> usize {
        self.active
    }

    pub(crate) fn toggle_pinned(&mut self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            tab.stored.is_pinned = !tab.stored.is_pinned;
            cx.emit(PaneEvent::Changed);
            cx.notify();
        }
    }

    pub fn active_tab_id(&self) -> Option<&TabId> {
        self.active_tab().map(|tab| &tab.id)
    }

    /// The id of the [`ItemKind`](crate::ItemKind) of the active tab, also while it is not loaded.
    pub(crate) fn active_kind(&self) -> Option<&Arc<str>> {
        Some(&self.active_tab()?.location.kind)
    }

    pub fn active_path(&self) -> Option<&VaultPath> {
        self.active_tab()?.location.path.as_ref()
    }

    /// Whether the active tab shows a file that is in no vault.
    pub(crate) fn shows_outside_file(&self) -> bool {
        let tab = self.active_tab();
        tab.is_some_and(|tab| tab.location.outside.is_some())
    }

    /// What the active tab shows, once it is loaded.
    pub fn active_item(&self) -> Option<&dyn ItemHandle> {
        self.active_tab()?.item()
    }

    /// The note in the active tab, when it has one and that is loaded.
    pub fn active_note(&self) -> Option<Entity<NoteView>> {
        self.active_item()?.downcast()
    }

    /// The note in the active tab, or the one that shows beside its content.
    pub fn shown_note(&self, cx: &App) -> Option<Entity<NoteView>> {
        let beside = || self.active_item()?.note_beside(cx);
        self.active_note().or_else(beside)
    }

    /// Whether the tab that shows still waits for what it opens.
    pub fn is_loading(&self) -> bool {
        let content = self.active_tab().map(|tab| &tab.content);
        matches!(content, Some(Content::Loading { .. }))
    }

    pub(crate) fn active(&self, cx: &App) -> Option<ActiveItem> {
        let tab = self.active_tab()?;
        Some(ActiveItem {
            location: tab.location(cx),
            item: tab.item().map(ItemHandle::boxed_clone),
        })
    }

    pub(crate) fn active_title(&self, cx: &App) -> Option<SharedString> {
        Some(self.active_tab()?.title(cx))
    }

    fn index_of(&self, id: &TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == *id)
    }

    pub(crate) fn tab(&self, id: &TabId) -> Option<&Tab> {
        self.tabs.get(self.index_of(id)?)
    }

    pub(crate) fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter()
    }

    /// Shows an item, in its tab when it has one here.
    pub fn open(
        &mut self,
        location: Location,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let index = self.position_of(&location);
        let index = index.unwrap_or_else(|| self.insert(Tab::new(location)));
        self.tabs[index].reveal = reveal;
        self.activate(index, window, cx);
        window.focus(&self.focus_handle(cx), cx);
    }

    /// Shows another item in a tab, in place of what it shows now, without asking anything. Returns
    /// what was there.
    pub(crate) fn replace(
        &mut self,
        id: &TabId,
        location: Location,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Location> {
        let index = self.index_of(id)?;
        let left = self.tabs[index].location(cx);
        let leaving = self.leaving(index, cx);
        self.tabs[index] = Tab {
            id: id.clone(),
            location,
            stored: TabState {
                id: id.0.clone(),
                ..TabState::default()
            },
            reveal,
            content: Content::Asleep,
            leaving,
        };
        self.activate(index, window, cx);
        window.focus(&self.focus_handle(cx), cx);
        Some(left)
    }

    fn leaving(&self, index: usize, cx: &mut Context<Self>) -> Option<Leaving> {
        let tab = &self.tabs[index];
        let before = || Some(tab.leaving.as_ref()?.view.clone());
        let view = tab.item().map(ItemHandle::view).or_else(before)?;
        let id = tab.id.clone();
        let end = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LONGEST_LEAVING).await;
            this.update(cx, |this, cx| {
                if let Some(index) = this.index_of(&id) {
                    this.tabs[index].leaving = None;
                    cx.notify();
                }
            })
            .ok();
        });
        Some(Leaving { view, _end: end })
    }

    /// Puts a tab after the active one.
    fn insert(&mut self, tab: Tab) -> usize {
        let index = (self.active + 1).min(self.tabs.len());
        self.tabs.insert(index, tab);
        index
    }

    /// Shows the tab at this place. Does nothing when there is none.
    pub fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let ids = [self.active, index].map(|index| self.tabs.get(index).map(|tab| tab.id.clone()));
        for id in ids.into_iter().flatten() {
            self.recent.retain(|recent| *recent != id);
            self.recent.insert(0, id);
        }
        self.show(index, window, cx);
    }

    /// Goes through the tabs in the order of their last use. That order stays as it is until the
    /// user chooses a tab in another way, so that several steps lead further back.
    pub fn activate_recent(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let mut order: Vec<_> = self
            .recent
            .iter()
            .filter_map(|id| self.index_of(id))
            .collect();
        let never_shown = (0..self.tabs.len()).filter(|index| !order.contains(index));
        order.extend(never_shown.collect::<Vec<_>>());
        if let Some(place) = order.iter().position(|index| *index == self.active) {
            let next = (place as isize + step).rem_euclid(order.len() as isize);
            self.show(order[next as usize], window, cx);
        }
    }

    /// Whether the keyboard is in the shown tab, also in a bar over its text.
    fn has_focus(&self, window: &Window, cx: &App) -> bool {
        let content = self.focus_handle(cx);
        content.is_focused(window) || self.focus.contains_focused(window, cx)
    }

    fn show(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.tabs.len() {
            return;
        }
        let had_focus = self.has_focus(window, cx);
        self.active = index;
        self.show_active(window, cx);
        if let Some(item) = self.active_item().map(ItemHandle::boxed_clone) {
            // The item itself may be what shows its tab.
            cx.defer(move |cx| item.activated(cx));
        }
        if had_focus {
            window.focus(&self.focus_handle(cx), cx);
        }
        cx.emit(PaneEvent::Activated);
        cx.notify();
    }

    pub fn activate_next(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len() as isize;
        if count > 0 {
            let next = (self.active as isize + step).rem_euclid(count);
            self.activate(next as usize, window, cx);
        }
    }

    /// Opens the item of the active tab when it is not there yet.
    pub(crate) fn show_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        match &tab.content {
            Content::Loaded { item, .. } => {
                if let Some(reveal) = tab.reveal.take() {
                    item.show(&reveal, cx);
                }
            }
            Content::Loading { .. } => {}
            Content::Asleep | Content::Missing | Content::Failed { .. } => {
                let Some(kind) = ItemKinds::get(&tab.location.kind, cx).cloned() else {
                    tab.content = Content::Missing;
                    return;
                };
                let request = OpenItem {
                    location: tab.location.clone(),
                    vault: self.vault.clone(),
                    workspace: self.workspace.clone(),
                };
                let id = tab.id.clone();
                let mut opened = kind.open(request, window, cx);
                if let Some(opened) = (&mut opened).now_or_never() {
                    return self.finish_loading(&id, kind, opened, window, cx);
                }
                let opening = kind.clone();
                let task = cx.spawn_in(window, async move |this, cx| {
                    let opened = opened.await;
                    this.update_in(cx, |this, window, cx| {
                        this.finish_loading(&id, opening, opened, window, cx);
                    })
                    .ok();
                });
                tab.content = Content::Loading { kind, _task: task };
            }
        }
    }

    fn finish_loading(
        &mut self,
        id: &TabId,
        kind: Rc<ItemKind>,
        opened: anyhow::Result<Box<dyn ItemHandle>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let had_focus = self.focus.is_focused(window);
        let is_shown = index == self.active;
        let tab = &mut self.tabs[index];
        tab.leaving = None;
        tab.content = match opened {
            Ok(item) => {
                // Nobody waits for the name of a note that they left before it was there.
                let reveal = tab.reveal.take();
                if let Some(reveal) = reveal.filter(|it| is_shown || *it != Reveal::Title) {
                    item.show(&reveal, cx);
                }
                loaded(kind, item, id.clone(), cx)
            }
            Err(error) => {
                log::warn!("a tab of the kind {:?} did not open: {error:#}", kind.id());
                Content::Failed {
                    kind,
                    error: error.to_string().into(),
                }
            }
        };
        if index == self.active {
            if had_focus {
                window.focus(&self.focus_handle(cx), cx);
            }
            cx.emit(PaneEvent::ItemChanged);
        }
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    /// Lets go of items whose kind is gone, and opens those whose kind is back. The state of the
    /// tabs stays.
    fn follow_kinds(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_focus = self.has_focus(window, cx);
        let mut has_changed = false;
        for tab in &mut self.tabs {
            let kind = ItemKinds::get(&tab.location.kind, cx);
            let is_current = match &tab.content {
                Content::Asleep => true,
                Content::Missing => kind.is_none(),
                Content::Loading { kind: used, .. }
                | Content::Loaded { kind: used, .. }
                | Content::Failed { kind: used, .. } => {
                    kind.is_some_and(|kind| Rc::ptr_eq(kind, used))
                }
            };
            if !is_current {
                tab.fall_asleep(cx);
                has_changed = true;
            }
        }
        if !has_changed {
            return;
        }
        self.show_active(window, cx);
        if had_focus {
            window.focus(&self.focus_handle(cx), cx);
        }
        cx.emit(PaneEvent::ItemChanged);
        cx.notify();
    }

    /// Takes a tab out without asking anything.
    pub(crate) fn remove(
        &mut self,
        id: &TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Tab> {
        let index = self.index_of(id)?;
        let had_focus = self.has_focus(window, cx);
        let mut tab = self.tabs.remove(index);
        self.recent.retain(|recent| recent != id);
        tab.location = tab.location(cx);
        if index < self.active || self.active == self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
        self.show_active(window, cx);
        if had_focus {
            window.focus(&self.focus_handle(cx), cx);
        }
        cx.emit(PaneEvent::Activated);
        cx.notify();
        Some(tab)
    }

    /// Puts in a tab from another pane.
    pub(crate) fn adopt(
        &mut self,
        mut tab: Tab,
        place: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tab.content = match mem::replace(&mut tab.content, Content::Asleep) {
            Content::Loaded { kind, item, .. } => loaded(kind, item, tab.id.clone(), cx),
            Content::Loading { .. } => Content::Asleep,
            content => content,
        };
        let index = self
            .position_of(&tab.location)
            .unwrap_or_else(|| match place {
                Some(place) => {
                    let place = place.min(self.tabs.len());
                    self.tabs.insert(place, tab);
                    place
                }
                None => self.insert(tab),
            });
        self.activate(index, window, cx);
        window.focus(&self.focus_handle(cx), cx);
    }

    /// Moves a tab before the one that is at `place` now.
    pub(crate) fn reorder(
        &mut self,
        id: &TabId,
        place: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from) = self.index_of(id) else {
            return;
        };
        let place = if from < place { place - 1 } else { place };
        let tab = self.tabs.remove(from);
        self.tabs.insert(place.min(self.tabs.len()), tab);
        self.activate(place, window, cx);
    }

    /// A tab like the active one, for another pane.
    pub(crate) fn copy_of_active(&self, cx: &App) -> Option<Tab> {
        Some(Tab::new(self.active_tab()?.location(cx)))
    }

    pub(crate) fn follow_move(&mut self, from: &VaultPath, to: &VaultPath, cx: &mut Context<Self>) {
        for tab in &mut self.tabs {
            let path = &mut tab.location.path;
            if let Some(moved) = path.as_ref().and_then(|path| moved_path(path, from, to)) {
                *path = Some(moved);
            }
        }
        cx.emit(PaneEvent::Changed);
        cx.notify();
    }

    pub(crate) fn tabs_within(&self, path: &VaultPath) -> Vec<TabId> {
        let is_within = |tab: &&Tab| {
            let own = tab.location.path.as_ref();
            own.is_some_and(|own| own.is_within(path))
        };
        let within = self.tabs.iter().filter(is_within);
        within.map(|tab| tab.id.clone()).collect()
    }

    fn tab_bar(&self, raised: Option<RaisedTabs>, is_current: bool, cx: &Context<Self>) -> TabBar {
        let tabs = self.tabs.iter().map(|tab| {
            let has_problem = tab.item().is_some_and(|item| item.has_problem(cx));
            let id = gpui::ElementId::Name(tab.id.0.to_string().into());
            let shown = ui::Tab::new(id, self.label(tab, cx));
            let shown = match self.icon_of(tab, cx) {
                Some(icon) => shown.icon(icon),
                None => shown,
            };
            let shown = shown.modified(has_problem).pinned(tab.is_pinned());
            shown.drag(DraggedTab {
                pane: self.id.clone(),
                tab: tab.id.clone(),
            })
        });
        let (selecting, closing) = (cx.weak_entity(), cx.weak_entity());
        let (dropping, showing) = (cx.weak_entity(), cx.weak_entity());
        TabBar::new("tabs", tr!("Tabs"))
            .when_some(raised, TabBar::raised)
            .current(is_current)
            .tabs(tabs)
            .active(self.active)
            .on_select(move |index, window, cx| {
                selecting
                    .update(cx, |this, cx| this.activate(index, window, cx))
                    .ok();
            })
            .on_close(move |index, _, cx| {
                closing
                    .update(cx, |this, cx| {
                        if let Some(tab) = this.tabs.get(index) {
                            cx.emit(PaneEvent::CloseRequested(tab.id.clone()));
                        }
                    })
                    .ok();
            })
            .on_drop(move |dragged: &DraggedTab, place, _, cx| {
                let dragged = dragged.clone();
                dropping
                    .update(cx, |_, cx| {
                        cx.emit(PaneEvent::TabDropped { dragged, place })
                    })
                    .ok();
            })
            .tab_menu(move |index, menu, window, cx| {
                showing
                    .update(cx, |this, cx| this.activate(index, window, cx))
                    .ok();
                let is_pinned = showing.upgrade().is_some_and(|this| {
                    let tab = this.read(cx).tabs.get(index);
                    tab.is_some_and(Tab::is_pinned)
                });
                let pin = Commands::menu_item(&TogglePinnedTab, cx).checked(is_pinned);
                let menu = menu
                    .item(Commands::menu_item(&CloseTab, cx).disabled(is_pinned))
                    .item(Commands::menu_item(&CloseOtherTabs, cx))
                    .item(Commands::menu_item(&CloseTabsToRight, cx))
                    .separator()
                    .item(pin)
                    .separator()
                    .item(Commands::menu_item(&SplitRight, cx))
                    .item(Commands::menu_item(&SplitDown, cx))
                    .item(Commands::menu_item(&MoveTabToNextPane, cx))
                    .separator()
                    .item(Commands::menu_item(&Rename, cx))
                    .item(Commands::menu_item(&RevealInFinder, cx))
                    .item(Commands::menu_item(&CopyPath, cx));
                let about = showing.upgrade().and_then(|this| {
                    let this = this.read(cx);
                    let tab = this.tabs.get(index)?;
                    let vault = this.workspace.upgrade()?.read(cx).vault().clone();
                    Some((tab.id.clone(), tab.location.clone(), vault))
                });
                match about {
                    Some((id, location, vault)) => {
                        tab_menu::add_to(menu, &id, &location, &vault, cx)
                    }
                    None => menu,
                }
            })
    }

    /// The tabs, and a button for another one.
    pub(crate) fn tabs_with_button(
        &self,
        is_hidden: bool,
        is_current: bool,
        is_window_top: bool,
        cx: &Context<Self>,
    ) -> Option<Tabs> {
        if self.tabs.is_empty() || is_hidden {
            return None;
        }
        let another = Button::icon_only("another-tab", IconName::Plus, tr!("Open Another Note"));
        let another = another.action(Box::new(OpenQuickSwitcher));
        let end = div()
            .flex()
            .flex_1()
            .items_center()
            .h_full()
            .child(div().flex_none().pl(AFTER_TABS).child(another))
            .child(free_area(is_window_top));
        let raised = has_plain_page(cx).then(RaisedTabs::default);
        let tabs = self.tab_bar(raised.clone(), is_current, cx).end(end);
        let element = tabs.into_any_element();
        Some(Tabs { element, raised })
    }

    fn drag_over<T: 'static>(
        &mut self,
        event: &DragMoveEvent<T>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = DropPlace::at(event.event.position, event.bounds);
        if self.drop_place != place {
            self.drop_place = place;
            let pane = event.bounds.size;
            match &mut self.drop_mark {
                Some(mark) => mark.show(place, pane),
                mark => *mark = place.map(|place| DropMark::new(place, pane, cx)),
            }
            cx.notify();
        }
    }

    fn icon_of(&self, tab: &Tab, cx: &App) -> Option<IconName> {
        ItemKinds::get(&tab.location.kind, cx)?.tab_icon()
    }

    /// The title, with the folder of the file when another tab has the same title.
    fn label(&self, tab: &Tab, cx: &App) -> SharedString {
        let title = tab.title(cx);
        let is_ambiguous = self
            .tabs
            .iter()
            .any(|other| !other.location.is_about_same(&tab.location) && other.title(cx) == title);
        match tab.location.folder_name() {
            Some(folder) if is_ambiguous => format!("{title} ({folder})").into(),
            _ => title,
        }
    }

    /// A greeting, what to do first, and the notes that were open last.
    fn empty(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        const WIDTH: f32 = 320.;
        const MOST_RECENT: usize = 5;
        let actions: [&dyn gpui::Action; 4] = [
            &NewNote,
            &OpenQuickSwitcher,
            &SearchVault,
            &OpenCommandPalette,
        ];
        let commands = actions.into_iter().filter_map(|action| {
            let command = Commands::find(action, cx)?;
            let hint = KeybindingHint::for_action(action, window, cx);
            let action = action.boxed_clone();
            Some(
                ListRow::new(
                    SharedString::from(command.id().to_string()),
                    command.label(),
                )
                .end(div().flex_none().children(hint.map(KeybindingHint::caps)))
                .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx)),
            )
        });
        let recent = self.workspace.upgrade();
        let recent = recent.map(|workspace| workspace.read(cx).recent_notes().to_vec());
        let recent = recent.unwrap_or_default().into_iter().take(MOST_RECENT);
        let recent: Vec<_> = recent
            .enumerate()
            .map(|(index, path)| {
                let folder = path.parent().filter(|folder| !folder.is_root());
                let folder = folder.map(|folder| folder.name().to_owned());
                let folder = Label::new(folder.unwrap_or_default()).size(LabelSize::Small);
                let workspace = self.workspace.clone();
                let opened = path.clone();
                let row = ListRow::new(("recent", index), title(&path).to_owned())
                    .end(folder.tone(Tone::Muted))
                    .on_click(move |_, window, cx| {
                        let path = opened.clone();
                        workspace
                            .update(cx, |workspace, cx| {
                                workspace.open_path(path, None, window, cx)
                            })
                            .ok();
                    });
                NoteSpot::row(path, 0, row)
            })
            .collect();
        let has_recent = !recent.is_empty();
        let greeting = greeting(Zoned::now().hour());
        centered().child(
            div()
                .flex()
                .flex_col()
                .w(rems_from_px(WIDTH))
                .max_w_full()
                .child(
                    div()
                        .px(rems_from_px(10.))
                        .pb(rems_from_px(18.))
                        .text_size(rems_from_px(26.))
                        .font_weight(FontWeight::BOLD)
                        .text_color(cx.theme().colors.text)
                        .child(greeting.as_str()),
                )
                .children(commands.collect::<Vec<_>>())
                .when(has_recent, |page| {
                    let heading = Label::new(tr!("Recent")).size(LabelSize::Small);
                    page.child(
                        div()
                            .px(rems_from_px(10.))
                            .pt(rems_from_px(18.))
                            .pb(rems_from_px(6.))
                            .child(heading.tone(Tone::Muted)),
                    )
                })
                .children(recent),
        )
    }

    fn failure(&self, tab: &Tab, error: &SharedString, cx: &App) -> impl IntoElement + use<> {
        let path = tab.location.path.as_ref();
        let location = path.map(|path| self.vault.read(cx).vault().location_of(path));
        centered()
            .child(Label::new(tr!("This tab cannot be shown")).size(LabelSize::Large))
            .child(Label::new(error.clone()).tone(Tone::Muted))
            .children(location.map(|location| {
                Button::new("open-elsewhere", tr!("Open in Default App"))
                    .variant(ButtonVariant::Outline)
                    .icon(IconName::ExternalLink)
                    .on_click(move |_, _, cx| cx.open_with_system(&location))
            }))
    }

    fn missing(tab: &Tab, cx: &App) -> impl IntoElement + use<> {
        let text = tr!(
            "Nothing here shows “{kind}” now. The tab comes back with its plugin.",
            kind = tab.location.kind
        );
        centered()
            .debug_selector(|| "missing-view".into())
            .child(Label::new(tab.title(cx)).size(LabelSize::Large))
            .child(Label::new(text).tone(Tone::Muted))
    }
}

fn centered() -> gpui::Div {
    div()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(rems_from_px(12.))
}

fn loaded(
    kind: Rc<ItemKind>,
    item: Box<dyn ItemHandle>,
    tab: TabId,
    cx: &mut Context<Pane>,
) -> Content {
    let pane = cx.weak_entity();
    let on_event = move |event, cx: &mut App| {
        pane.update(cx, |pane, cx| {
            if event == ItemEvent::Changed {
                if pane.active_tab_id() == Some(&tab) {
                    cx.emit(PaneEvent::ItemChanged);
                }
                cx.notify();
            }
            cx.emit(PaneEvent::Changed);
        })
        .ok();
    };
    Content::Loaded {
        kind,
        _events: item.subscribe(cx, Box::new(on_event)),
        item,
    }
}

impl Tab {
    fn new(location: Location) -> Self {
        let stored = TabState {
            id: new_id().into(),
            ..TabState::default()
        };
        Self::restored(location, stored)
    }

    fn restored(location: Location, stored: TabState) -> Self {
        Self {
            id: TabId(stored.id.clone()),
            location,
            stored,
            reveal: None,
            content: Content::Asleep,
            leaving: None,
        }
    }

    fn state(&self, root: &Path, is_active: bool, cx: &App) -> TabState {
        let Location {
            kind, path, state, ..
        } = self.location(cx);
        let is_note = *kind == *NoteView::KIND;
        let is_markdown = path.as_ref().is_some_and(VaultPath::is_markdown);
        let mut stored = TabState {
            file_path: path.map_or_else(String::new, |path| {
                root.join(path.as_str()).display().to_string()
            }),
            title: self.title(cx).to_string(),
            is_suspended: !is_active,
            ..self.stored.clone()
        };
        if is_note {
            stored.tab_type = TabType::File;
            stored.file_kind = is_markdown.then(|| "markdown".to_owned());
            stored.position = NotePosition::from(&state);
        } else {
            stored.tab_type = TabType::View;
            stored.view_id = Some(kind);
            stored.view_state = Some(state);
        }
        stored
    }

    /// With the state that the item has now.
    pub(crate) fn location(&self, cx: &App) -> Location {
        let mut location = self.location.clone();
        if let Some(item) = self.item() {
            location.state = item.state(cx);
        }
        location
    }

    pub(crate) fn id(&self) -> &TabId {
        &self.id
    }

    fn is_temporary(&self, cx: &App) -> bool {
        let kind = ItemKinds::get(&self.location.kind, cx);
        kind.is_some_and(|kind| kind.is_temporary())
    }

    pub(crate) fn is_pinned(&self) -> bool {
        self.stored.is_pinned
    }

    pub(crate) fn item(&self) -> Option<&dyn ItemHandle> {
        match &self.content {
            Content::Loaded { item, .. } => Some(&**item),
            _ => None,
        }
    }

    pub(crate) fn title(&self, cx: &App) -> SharedString {
        if let Some(item) = self.item() {
            return item.title(cx);
        }
        if let Some(path) = &self.location.path {
            return title(path).to_owned().into();
        }
        if let Some(name) = self.location.outside.as_ref().and_then(|it| it.file_name()) {
            return name.to_string_lossy().into_owned().into();
        }
        let stored = &self.stored.title;
        match ItemKinds::get(&self.location.kind, cx) {
            Some(kind) if stored.is_empty() || kind.was_called(stored) => kind.title(),
            None if stored.is_empty() => self.location.kind.to_string().into(),
            _ => stored.clone().into(),
        }
    }

    fn fall_asleep(&mut self, cx: &mut App) {
        self.location = self.location(cx);
        self.stored.title = self.title(cx).to_string();
        if let Content::Loaded { item, .. } = mem::replace(&mut self.content, Content::Asleep) {
            item.flush(cx).detach();
        }
    }
}

fn greeting(hour: i8) -> Text {
    match hour {
        5..12 => tr!("Good morning"),
        12..18 => tr!("Good afternoon"),
        _ => tr!("Good evening"),
    }
}

pub(crate) fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Focusable for Pane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.active_item()
            .map_or_else(|| self.focus.clone(), |item| item.focus_handle(cx))
    }
}

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar = self.workspace.upgrade().and_then(|workspace| {
            let workspace = workspace.read(cx);
            workspace.is_split().then(|| {
                let ends = workspace.ends_of(&self.id, window, cx);
                let (is_active, is_top) =
                    (workspace.is_active(&self.id), workspace.is_at_top(&self.id));
                let tabs = self.tabs_with_button(false, is_active, is_top, cx);
                let (bar, top) = top_bar(ends, tabs, is_top, cx);
                (bar, has_plain_page(cx).then(|| workspace.place_page(top)))
            })
        });
        let (bar, page) = bar.unzip();
        let content = match self.active_tab() {
            None => self.empty(window, cx).into_any_element(),
            Some(tab) => match &tab.content {
                Content::Loaded { item, .. } => item.view().into_any_element(),
                Content::Failed { error, .. } => self.failure(tab, error, cx).into_any_element(),
                Content::Missing => Self::missing(tab, cx).into_any_element(),
                Content::Asleep | Content::Loading { .. } => div()
                    .size_full()
                    .when_some(tab.leaving.as_ref(), |content, leaving| {
                        content
                            .child(leaving.view.clone())
                            .child(div().absolute().inset_0().occlude())
                    })
                    .into_any_element(),
            },
        };
        if !cx.has_active_drag() {
            self.drop_place = None;
        }
        if let Some(mark) = &mut self.drop_mark {
            if self.drop_place.is_none() {
                mark.show(None, Size::default());
            }
            if mark.advance(cx) {
                window.request_animation_frame();
            }
        }
        self.drop_mark.take_if(|mark| mark.is_gone());
        let drop_mark = self.drop_mark.as_ref().map(|mark| mark.render(cx));
        div()
            .key_context("Pane")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(look::has_own_page(cx), |pane| pane.bg(look::page_color(cx)))
            .children(page.flatten())
            .children(bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .on_drag_move(cx.listener(Self::drag_over::<DraggedNode>))
                    .on_drag_move(cx.listener(Self::drag_over::<DraggedTab>))
                    .on_drop(cx.listener(|this, dragged: &DraggedNode, _, cx| {
                        let edge = this.drop_place.take().and_then(DropPlace::edge);
                        if let Ok(path) = VaultPath::parse(&dragged.id) {
                            cx.emit(PaneEvent::FileDropped { path, edge });
                        }
                    }))
                    .on_drop(cx.listener(|this, dragged: &DraggedTab, _, cx| {
                        let dragged = dragged.clone();
                        let edge = this.drop_place.take().and_then(DropPlace::edge);
                        cx.emit(match edge {
                            Some(edge) => PaneEvent::TabDroppedAt { dragged, edge },
                            None => PaneEvent::TabDropped {
                                dragged,
                                place: this.tabs.len(),
                            },
                        });
                    }))
                    .child(content)
                    .children(drop_mark),
            )
    }
}
