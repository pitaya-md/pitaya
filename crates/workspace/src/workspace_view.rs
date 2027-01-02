mod closing;
mod files;
mod layout;
mod page_shape;
pub(crate) mod sidebars;
mod slide;
mod status;
pub(crate) mod top_bar;

use std::{collections::BTreeMap, ops::Range, sync::Arc, time::Duration};

use editor::actions::KeepPrimarySelection;
use gpui::{
    AnyView, App, AppContext, Bounds, ClipboardItem, Context, Entity, FocusHandle, Focusable,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Render, SharedString,
    Styled, Subscription, Task, WeakEntity, Window, canvas, div, prelude::FluentBuilder,
};
use language::{Language, Name, Text, tr};
use markdown_ui::{
    NoteMode, OpenLink,
    actions::{ToggleReading, ToggleSource},
};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Deserialize;
use serde_json::Value;
use settings::{ColorScheme, FontSize, SettingsFile, VaultSettings};
use settings_ui::{DeviceConfig, LanguageInUse, SettingsStore};
use theme::Hook;
use ui::{
    Cancel, FloatingMenu, ModalKind, ModalLayer, ThemeContext, Toast, ToastId, ToastKind,
    ToastLayer, theme_picture,
};
use vault::VaultPath;

pub use files::FileMover;
pub(crate) use sidebars::Sidebar;
use sidebars::{ShownLink, sheet};
use status::ShownStatusItem;

use self::{
    layout::Arriving,
    page_shape::{PagePaint, Pages},
    top_bar::{has_plain_page, window_bar},
};
use crate::{
    actions::*,
    command_palette::{CommandDelegate, CommandPalette},
    commands::{Commands, RunCommand},
    drop_place::Edge,
    file_tree::FileTree,
    history::{History, Step},
    item::{ItemKinds, Location, OpenItem, Reveal},
    look,
    material::SidebarMaterial,
    note_hover::NoteHover,
    note_view::{self, NoteView},
    open_vault::{OpenVault, OpenVaultEvent},
    pane::{OpenIn, Pane, PaneEvent, TabId},
    pane_tree::{PaneId, PaneTree, SplitDirection, SplitSide},
    panel::{PanelKinds, Side},
    picker::Picker,
    quick_switcher::{NoteDelegate, QuickSwitcher, Searched},
    registry::Registered,
    session::Session,
    sidebar_link::SidebarLinks,
    status_bar::StatusItemKinds,
    vault_search::VaultSearch,
    vault_switcher::VaultDelegate,
    window_layer::WindowLayer,
};

const SESSION_DELAY: Duration = Duration::from_secs(1);
const MOST_RECENT_NOTES: usize = 50;
const MOST_CLOSED_TABS: usize = 20;
const MOST_RECENT_COMMANDS: usize = 20;

/// The window of an open vault: its panes, the sidebar, and what is above them.
pub struct Workspace {
    vault: Entity<OpenVault>,
    layout: PaneTree,
    panes: FxHashMap<PaneId, (Entity<Pane>, Subscription)>,
    active_pane: PaneId,
    left: Sidebar,
    right: Sidebar,
    links: Vec<ShownLink>,
    /// What panels keep, by their id. Those that are not there now keep theirs.
    panel_states: BTreeMap<Arc<str>, Value>,
    status_items: Vec<ShownStatusItem>,
    material: Entity<SidebarMaterial>,
    pages: Pages,
    arriving: Option<Arriving>,
    history: History,
    modals: Entity<ModalLayer>,
    menu: Entity<FloatingMenu>,
    toasts: Entity<ToastLayer>,
    note_hover: Entity<NoteHover>,
    /// Says that the vault folder is gone.
    lost_toast: Option<ToastId>,
    layers: Vec<AnyView>,
    /// Whether the window shows only the note.
    is_writing: bool,
    closing: FxHashSet<TabId>,
    closed_tabs: Vec<Location>,
    /// Whether the window has no room for a sidebar beside a note.
    is_narrow: bool,
    recent_notes: Vec<VaultPath>,
    recent_commands: Vec<Arc<str>>,
    shows_note_preview: bool,
    bounds: Bounds<Pixels>,
    has_new_session: bool,
    session_writer: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(
        vault: Entity<OpenVault>,
        session: Session,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut panel_states = session.panels;
        if let Ok(expanded) = serde_json::to_value(session.expanded_folders) {
            panel_states.insert(FileTree::ID.into(), expanded);
        }
        let config = vault.read(cx).config().read(cx);
        let (settings, hotkeys) = (config.settings.clone(), config.hotkeys.clone());
        let mut subscriptions = vec![
            Self::report_failures(&settings, tr!("The settings are not in use"), cx),
            Self::report_failures(&hotkeys, tr!("The shortcuts are not in use"), cx),
            cx.subscribe_in(&vault, window, Self::handle_vault_event),
            cx.observe_global_in::<PanelKinds>(window, Self::follow_panels),
            cx.observe_global_in::<SidebarLinks>(window, |this, _, cx| this.follow_links(cx)),
            cx.observe_global_in::<StatusItemKinds>(window, Self::follow_status_items),
            cx.observe_global_in::<LanguageInUse>(window, |this, window, cx| {
                this.tell_active(window, cx);
            }),
            // What had the focus can be gone, and without a focus no shortcut works.
            cx.on_focus_lost(window, |this, window, cx| {
                let nearest = window.focus_lost_restore_target(cx);
                window.focus(&nearest.unwrap_or_else(|| this.focus_handle(cx)), cx);
            }),
            cx.observe_window_bounds(window, Self::follow_width),
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.vault.update(cx, |vault, cx| vault.save_all(cx));
                }
            }),
        ];
        subscriptions.push(cx.observe(&settings, |_, _, cx| {
            cx.notify();
        }));
        if cx.has_global::<DeviceConfig>() {
            let device = DeviceConfig::store(cx).clone();
            subscriptions.push(cx.observe_in(&device, window, |this, _, window, cx| {
                this.follow_writing_mode(window, cx);
                this.follow_width(window, cx);
            }));
        }
        let this = cx.weak_entity();
        let note_hover = cx.new(|cx| NoteHover::new(vault.clone(), this, window, cx));
        let mut this = Self {
            note_hover,
            layout: session.split_tree,
            panes: FxHashMap::default(),
            active_pane: session.active_pane_id,
            left: Sidebar::new(session.left_sidebar),
            right: Sidebar::new(session.right_sidebar),
            links: Vec::new(),
            panel_states,
            status_items: Vec::new(),
            material: cx.new(|cx| SidebarMaterial::new(window, cx)),
            pages: Pages::default(),
            arriving: None,
            history: History::default(),
            modals: cx.new(|_| ModalLayer::new()),
            menu: cx.new(FloatingMenu::new),
            toasts: cx.new(|_| ToastLayer::new()),
            lost_toast: None,
            layers: WindowLayer::open_all(&vault, window, cx),
            is_writing: false,
            closing: FxHashSet::default(),
            closed_tabs: Vec::new(),
            is_narrow: false,
            recent_notes: Vec::new(),
            recent_commands: session.recent_command_ids,
            shows_note_preview: session.quick_finder_preview,
            bounds: Bounds::default(),
            has_new_session: false,
            session_writer: None,
            vault,
            _subscriptions: subscriptions,
        };
        for (id, state) in session.panes {
            let vault = this.vault.clone();
            let workspace = cx.weak_entity();
            let pane = cx.new(|cx| Pane::restore(id.clone(), state, vault, workspace, window, cx));
            this.add_pane(id, pane, window, cx);
        }
        for (pane, _) in this.panes.values() {
            pane.update(cx, |pane, cx| pane.show_active(window, cx));
        }
        this.follow_panels(window, cx);
        this.follow_links(cx);
        this.follow_status_items(window, cx);
        this.active_changed(window, cx);
        this.follow_writing_mode(window, cx);
        this.follow_width(window, cx);
        window.focus(&this.pane().focus_handle(cx), cx);
        this.look_for_recovered(window, cx);
        this
    }

    pub fn vault(&self) -> &Entity<OpenVault> {
        &self.vault
    }

    /// The pane that commands are about.
    pub fn pane(&self) -> &Entity<Pane> {
        &self.panes[&self.active_pane].0
    }

    pub fn panes(&self) -> impl Iterator<Item = &Entity<Pane>> {
        self.layout.panes().into_iter().map(|id| &self.panes[id].0)
    }

    pub fn is_sidebar_shown(&self, side: Side) -> bool {
        self.sidebar(side).is_open()
    }

    /// Whether the window shows only the note, as the user chose for this computer.
    pub fn is_writing(&self) -> bool {
        self.is_writing
    }

    /// Follows a link in the preview of the note `from`, which goes away.
    pub(crate) fn open_link_of_preview(
        &mut self,
        from: VaultPath,
        link: OpenLink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.note_hover.update(cx, NoteHover::hide);
        self.open_link(from, link, window, cx);
    }

    pub fn focus_active(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.pane().focus_handle(cx), cx);
    }

    /// The notes that were shown last, the latest first.
    pub fn recent_notes(&self) -> &[VaultPath] {
        &self.recent_notes
    }

    /// Whether the quick switcher shows the selected note, which the session remembers.
    pub(crate) fn set_shows_note_preview(&mut self, shows: bool, cx: &mut Context<Self>) {
        self.shows_note_preview = shows;
        self.session_changed(cx);
    }

    pub fn recent_commands(&self) -> &[Arc<str>] {
        &self.recent_commands
    }

    fn add_pane(
        &mut self,
        id: PaneId,
        pane: Entity<Pane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = cx.subscribe_in(&pane, window, {
            let id = id.clone();
            move |this, _, event, window, cx| this.handle_pane_event(&id, event, window, cx)
        });
        self.panes.insert(id, (pane, events));
    }

    fn handle_pane_event(
        &mut self,
        id: &PaneId,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PaneEvent::CloseRequested(tab) => self.close_tab(id.clone(), tab.clone(), window, cx),
            PaneEvent::Focused => self.pane_focused(id, window, cx),
            PaneEvent::Activated => {
                self.active_pane = id.clone();
                self.active_changed(window, cx);
            }
            PaneEvent::Changed => self.session_changed(cx),
            PaneEvent::TabDropped { dragged, place } => {
                self.move_tab(&dragged.pane, &dragged.tab, id, Some(*place), window, cx);
            }
            PaneEvent::TabDroppedAt { dragged, edge } => {
                self.split_off(dragged, id, *edge, window, cx);
            }
            PaneEvent::FileDropped { path, edge } => {
                self.active_pane = id.clone();
                if let Some(edge) = edge
                    && let Some(location) = self.location_of(path, cx)
                {
                    self.split_at(*edge, window, cx);
                    self.open(location, window, cx);
                } else {
                    self.open_path(path.clone(), None, window, cx);
                }
            }
            PaneEvent::ItemChanged => {
                if self.active_pane == *id {
                    self.tell_active(window, cx);
                    cx.notify();
                }
            }
        }
    }

    pub(crate) fn remember_command(&mut self, id: Arc<str>, cx: &mut Context<Self>) {
        self.recent_commands.retain(|recent| *recent != id);
        self.recent_commands.insert(0, id);
        self.recent_commands.truncate(MOST_RECENT_COMMANDS);
        self.session_changed(cx);
    }

    /// Opens a dialog that `label` names to assistive technology. It closes with a
    /// [`DismissEvent`](gpui::DismissEvent) of `view`. A dialog that is already there stays as it is.
    pub fn open_modal<V: gpui::ManagedView>(
        &mut self,
        kind: ModalKind,
        label: impl Into<gpui::SharedString>,
        view: Entity<V>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let label = label.into();
        self.modals.update(cx, |modals, cx| {
            if kind == ModalKind::Dialog && modals.is_showing::<V>(&label) {
                return;
            }
            modals.open(kind, label, view, window, cx);
        });
    }

    fn run_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(run) = Commands::handler(id, cx) else {
            return;
        };
        let open = self.modals.read(cx).only_command();
        run(self, window, cx);
        self.modals.update(cx, |modals, cx| {
            if open.is_some() && modals.only_command() == open {
                modals.dismiss(window, cx);
            }
        });
    }

    /// The dialogs. The tabs behind an open one stay as they are: closing a tab closes the dialog.
    /// Commands run over a list such as the palette, which then goes, but not over other dialogs.
    fn dialogs(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        macro_rules! ignoring {
            ($($action:ident)*) => {
                div().absolute().inset_0()$(.on_action(|_: &$action, _, _| {}))*
            };
        }
        let modals = self.modals.read(cx);
        if !modals.is_open() {
            return div().child(self.modals.clone());
        }
        let layer = if modals.only_command().is_some() {
            self.modals.clone().into_any_element()
        } else {
            ignoring! {
                RunCommand OpenCommandPalette OpenQuickSwitcher SwitchVault ShowRecoveredTexts
            }
            .child(self.modals.clone())
            .into_any_element()
        };
        ignoring! {
            CloseOtherTabs CloseTabsToRight TogglePinnedTab ReopenTab
            NextTab PreviousTab NextRecentTab PreviousRecentTab
            SplitRight SplitDown MoveTabToNextPane FocusNextPane FocusSidebar
            GoBack GoForward
        }
        .on_action(|_: &CloseTab, window, cx| window.dispatch_action(Box::new(Cancel), cx))
        .child(layer)
    }

    /// Shows menus at any point of the window, for something that has no element of its own.
    pub fn floating_menu(&self) -> &Entity<FloatingMenu> {
        &self.menu
    }

    pub fn open_command_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<CommandPalette> {
        let workspace = cx.weak_entity();
        let not_offered = Commands::not_offered(self, cx);
        let unavailable = Commands::unavailable(self, cx);
        let recent = &self.recent_commands;
        let delegate =
            CommandDelegate::new(recent, &not_offered, unavailable, workspace, window, cx);
        let palette = cx.new(|cx| Picker::new(delegate, window, cx));
        self.open_modal(
            ModalKind::Command,
            tr!("Command palette"),
            palette.clone(),
            window,
            cx,
        );
        palette
    }

    pub fn open_quick_switcher(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<QuickSwitcher> {
        let vault = self.vault.read(cx);
        let searched = Searched {
            files: vault.files().clone(),
            exclusions: vault.exclusions().clone(),
            recent: self.recent_notes.clone(),
            vault: vault.vault().clone(),
            index: vault.search().read(cx).snapshot().clone(),
            icons: vault.note_icons().clone(),
        };
        let name = vault.vault().location().file_name().unwrap_or_default();
        let name = name.to_string_lossy().into_owned().into();
        let delegate = NoteDelegate::new(
            name,
            searched,
            self.shows_note_preview,
            cx.weak_entity(),
            cx,
        );
        let switcher = cx.new(|cx| Picker::new(delegate, window, cx));
        self.open_modal(
            ModalKind::Command,
            tr!("Go to note"),
            switcher.clone(),
            window,
            cx,
        );
        switcher
    }

    fn open_vault_switcher(
        &mut self,
        _: &SwitchVault,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.vault.read(cx).vault().location().to_owned();
        let delegate = VaultDelegate::new(&current, cx);
        let switcher = cx.new(|cx| Picker::new(delegate, window, cx));
        self.open_modal(
            ModalKind::Command,
            tr!("Switch vault"),
            switcher,
            window,
            cx,
        );
    }

    fn handle_vault_event(
        &mut self,
        _: &Entity<OpenVault>,
        event: &OpenVaultEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            OpenVaultEvent::FilesChanged => self.forget_missing(cx),
            OpenVaultEvent::Moved { from, to } => {
                for (pane, _) in self.panes.values() {
                    pane.update(cx, |pane, cx| pane.follow_move(from, to, cx));
                }
                let moved = |path: &VaultPath| crate::open_vault::moved_path(path, from, to);
                for path in &mut self.recent_notes {
                    *path = moved(path).unwrap_or_else(|| path.clone());
                }
                for closed in &mut self.closed_tabs {
                    if let Some(path) = closed.path.as_ref().and_then(moved) {
                        closed.path = Some(path);
                    }
                }
                self.history.follow_move(moved);
                self.active_changed(window, cx);
            }
            OpenVaultEvent::Trashed(path) => {
                for (pane, _) in self.panes.values() {
                    let tabs = pane.read(cx).tabs_within(path);
                    for tab in tabs {
                        pane.update(cx, |pane, cx| pane.remove(&tab, window, cx));
                    }
                }
                self.recent_notes.retain(|note| !note.is_within(path));
                self.drop_empty_panes(window, cx);
                self.forget_missing(cx);
            }
            OpenVaultEvent::NoteIconsChanged
            | OpenVaultEvent::FolderPagesChanged
            | OpenVaultEvent::Renamed { .. }
            | OpenVaultEvent::ExclusionsChanged
            | OpenVaultEvent::Vault(_) => {}
            OpenVaultEvent::Lost => self.show_lost(cx),
            OpenVaultEvent::Found => {
                if let Some(toast) = self.lost_toast.take() {
                    self.dismiss_toast(toast, cx);
                }
            }
        }
    }

    /// Says that the vault folder is gone, until it is back or the user says where it is.
    pub(crate) fn show_lost(&mut self, cx: &mut Context<Self>) {
        let toast = Toast::new(ToastKind::Error, tr!("The vault folder is gone"))
            .description(tr!(
                "It was moved, deleted or its disk was removed. Pitaya keeps what you write and \
                 saves it when the folder is back."
            ))
            .action(tr!("Locate…"), |window, cx| {
                window.dispatch_action(Box::new(LocateVault), cx);
            });
        let shown = self.toasts.update(cx, |toasts, cx| {
            if let Some(old) = self.lost_toast {
                toasts.dismiss(old, cx);
            }
            toasts.show(toast, cx)
        });
        self.lost_toast = Some(shown);
    }

    fn pane_focused(&mut self, id: &PaneId, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_pane != *id {
            self.active_pane = id.clone();
            self.active_changed(window, cx);
        }
    }

    /// Makes a pane the active one and gives it the keyboard.
    pub fn enter_pane(&mut self, pane: &Entity<Pane>, window: &mut Window, cx: &mut Context<Self>) {
        let id = pane.read(cx).id().clone();
        self.pane_focused(&id, window, cx);
        window.focus(&pane.focus_handle(cx), cx);
    }

    fn active_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.pane().read(cx);
        let path = pane.active_path().cloned();
        if let Some((active, tab)) = pane.active(cx).zip(pane.active_tab_id()) {
            self.history.visit(&self.active_pane, tab, active.location);
        }
        if let Some(path) = path {
            self.recent_notes.retain(|recent| *recent != path);
            self.recent_notes.insert(0, path);
            self.recent_notes.truncate(MOST_RECENT_NOTES);
        }
        self.uncover_note(window, cx);
        self.tell_active(window, cx);
        self.session_changed(cx);
        cx.notify();
    }

    /// Puts the active tab in the window's title, and tells the panels and the status bar about it
    /// as soon as they can read the workspace.
    fn tell_active(&self, window: &mut Window, cx: &mut Context<Self>) {
        let vault_name = self.vault.read(cx).vault().location().file_name();
        let vault_name = vault_name.map(|name| name.to_string_lossy().into_owned());
        let vault_name = vault_name.unwrap_or_default();
        let title = self.pane().read(cx).active_title(cx);
        window.set_window_title(&match title {
            Some(title) => format!("{title} — {vault_name}"),
            None => vault_name,
        });
        let this = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let Some(this) = this.upgrade() else {
                return;
            };
            let this = this.read(cx);
            let active = this.pane().read(cx).active(cx);
            let panels: Vec<_> = this.panels().cloned().collect();
            let status_items = this.status_items.iter();
            let status_items: Vec<_> = status_items.map(|shown| shown.item.clone()).collect();
            for panel in panels {
                panel.active_item_changed(active.as_ref(), window, cx);
            }
            for item in status_items {
                item.active_item_changed(active.as_ref(), window, cx);
            }
        });
    }

    fn forget_missing(&mut self, cx: &mut Context<Self>) {
        let files = self.vault.read(cx).files();
        let shown = self.pane().read(cx).active_path();
        let shown = shown.cloned();
        self.history
            .retain(|path| files.contains(path) || shown.as_ref() == Some(path));
    }

    /// Shows the note that was there before or after, in its pane while that has it, or in the tab
    /// that showed it.
    fn go(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.history.go(step) else {
            return;
        };
        let has_item = |id: &&PaneId| {
            let pane = self.panes.get(*id);
            pane.is_some_and(|(pane, _)| pane.read(cx).has(&place.location))
        };
        let shown = std::iter::once(&place.pane).chain(self.layout.panes());
        let shown = shown.into_iter().find(has_item).cloned();
        let is_shown = shown.is_some();
        let pane = shown.or_else(|| self.panes.contains_key(&place.pane).then_some(place.pane));
        self.active_pane = pane.unwrap_or_else(|| self.active_pane.clone());
        let tab = self.pane().read(cx).tab(&place.tab);
        if !is_shown && tab.is_some_and(|tab| !tab.is_pinned()) {
            return self.open_in_tab(place.tab, place.location, None, window, cx);
        }
        self.open(place.location, window, cx);
    }

    /// Shows an item in the active pane, in its tab when it has one there.
    pub fn open(&mut self, location: Location, window: &mut Window, cx: &mut Context<Self>) {
        self.pane()
            .clone()
            .update(cx, |pane, cx| pane.open(location, None, window, cx));
    }

    /// Shows a file in a tab, or in the app that the system has for it when no kind of tab opens it.
    /// A place in the text shows where the text is, also when another kind claims the file.
    pub fn open_path(
        &mut self,
        path: VaultPath,
        reveal: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_path_in(OpenIn::NewTab, path, reveal, window, cx);
    }

    /// Shows a file that the person chose in the sidebar, in the active tab unless they want a new
    /// one. A file that is in no vault keeps its tab, as nothing remembers it.
    pub fn open_from_sidebar(
        &mut self,
        path: VaultPath,
        in_new_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let place = match in_new_tab || self.pane().read(cx).shows_outside_file() {
            true => OpenIn::NewTab,
            false => OpenIn::ActiveTab,
        };
        self.open_path_in(place, path, None, window, cx);
    }

    /// Like [`open_path`](Self::open_path), and says where a file shows that has no tab yet.
    pub fn open_path_in(
        &mut self,
        place: OpenIn,
        path: VaultPath,
        reveal: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_and_reveal(place, path, reveal.map(Reveal::Range), window, cx);
    }

    fn open_and_reveal(
        &mut self,
        place: OpenIn,
        path: VaultPath,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let location = match reveal {
            Some(_) => Self::text_location(&path, cx),
            None => self.location_of(&path, cx),
        };
        let Some(location) = location else {
            let location = self.vault.read(cx).vault().location_of(&path);
            if is_foreign(&path) {
                let toast = Toast::new(ToastKind::Info, tr!("This file cannot be shown yet"))
                    .description(tr!("“{name}” stays as it is.", name = path.name()))
                    .action(tr!("Open in Default App"), move |_, cx| {
                        cx.open_with_system(&location);
                    });
                self.show_toast(toast, cx);
                return;
            }
            cx.open_with_system(&location);
            return;
        };
        self.open_in(place, location, reveal, window, cx);
    }

    fn open_in(
        &mut self,
        place: OpenIn,
        location: Location,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane().read(cx);
        let replaced = pane
            .active_tab()
            .filter(|tab| place == OpenIn::ActiveTab && !tab.is_pinned() && !pane.has(&location));
        match replaced.map(|tab| tab.id().clone()) {
            Some(tab) => self.open_in_tab(tab, location, reveal, window, cx),
            None => self
                .pane()
                .clone()
                .update(cx, |pane, cx| pane.open(location, reveal, window, cx)),
        }
    }

    /// Shows an item in place of what a tab of the active pane shows, once that is saved.
    fn open_in_tab(
        &mut self,
        tab: TabId,
        location: Location,
        reveal: Option<Reveal>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.active_pane.clone();
        self.leave_tab(
            pane.clone(),
            tab.clone(),
            window,
            cx,
            move |this, window, cx| {
                let Some((pane, _)) = this.panes.get(&pane) else {
                    return;
                };
                let left = pane.clone().update(cx, |pane, cx| {
                    pane.replace(&tab, location, reveal, window, cx)
                });
                if let Some(left) = left {
                    this.history.leave(&left);
                }
            },
        );
    }

    /// Shows a file that another program named. No other program opens it, whatever it is.
    pub(crate) fn show_file(
        &mut self,
        path: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.location_of(&path, cx).is_none() {
            let error = tr!("Pitaya cannot show “{path}”.");
            return self.report(tr!("This file was not opened"), &error, cx);
        }
        self.open_path(path, None, window, cx);
    }

    /// Shows a file that is no note, at what a link names after its `#`.
    pub fn open_subpath(
        &mut self,
        path: VaultPath,
        subpath: String,
        place: OpenIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(location) = self.location_of(&path, cx) else {
            return self.open_path_in(place, path, None, window, cx);
        };
        self.open_in(place, location, Some(Reveal::Subpath(subpath)), window, cx);
    }

    /// The item that shows a file, when some kind of tab does.
    pub fn location_of(&self, path: &VaultPath, cx: &App) -> Option<Location> {
        let path = self.vault.read(cx).folder_pages().file_of(path);
        let kind = ItemKinds::for_path(path, &self.vault, cx)?.id().clone();
        Some(Location::new(kind, Some(path.clone()), Value::Null))
    }

    fn text_location(path: &VaultPath, cx: &App) -> Option<Location> {
        let kind = ItemKinds::for_text(path, cx)?.id().clone();
        Some(Location::new(kind, Some(path.clone()), Value::Null))
    }

    /// Shows a file in a new pane beside the active one, or in the next pane when there is no room.
    pub fn open_to_side(&mut self, path: VaultPath, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(location) = self.location_of(&path, cx) {
            self.open_at_edge(location, Edge::Right, window, cx);
        }
    }

    /// Shows an item in the place of the open tab, when that tab shows the same file.
    pub fn open_instead(
        &mut self,
        location: Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane().read(cx);
        let tab = pane.active_tab().filter(|tab| {
            let old = tab.location(cx);
            !tab.is_pinned() && old.path == location.path && old.kind != location.kind
        });
        let replaced = tab.map(|tab| (pane.id().clone(), tab.id().clone()));
        self.open(location, window, cx);
        if let Some((pane, tab)) = replaced {
            self.close_tab(pane, tab, window, cx);
        }
    }

    /// Shows an item in a new pane at an edge of the active one, or in the next pane when there is
    /// no room.
    pub fn open_at_edge(
        &mut self,
        location: Location,
        edge: Edge,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (direction, side) = edge.split();
        if self.has_room(direction) {
            self.add_split(direction, side, window, cx);
        } else if let Some(next) = self.next_pane() {
            self.active_pane = next;
        }
        self.open(location, window, cx);
    }

    /// Goes to the tab that an item has in any pane. Returns whether there is one.
    pub fn show_tab_of(
        &mut self,
        location: &Location,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let panes = std::iter::once(&self.active_pane).chain(self.layout.panes());
        let mut with_item = panes.filter(|id| {
            let pane = self.panes.get(*id);
            pane.is_some_and(|(pane, _)| pane.read(cx).has(location))
        });
        let Some(pane) = with_item.next().cloned() else {
            return false;
        };
        self.active_pane = pane;
        self.open(location.clone(), window, cx);
        true
    }

    /// Another view of a note, for a place that is not a tab. It has the same document as every
    /// other view of the note, and whoever shows it flushes it before it goes away.
    pub fn note_view(
        &self,
        path: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<anyhow::Result<Entity<NoteView>>> {
        let request = OpenItem {
            location: Location::new(NoteView::KIND, Some(path), Value::Null),
            vault: self.vault.clone(),
            workspace: cx.weak_entity(),
        };
        note_view::open(request, window, cx)
    }

    pub fn session(&self, cx: &App) -> Session {
        let panes = self
            .panes
            .iter()
            .map(|(id, (pane, _))| (id.clone(), pane.read(cx).state(cx)));
        let mut panels = self.panel_states.clone();
        for sidebar in [&self.left, &self.right] {
            panels.extend(sidebar.states(cx));
        }
        let expanded = panels.remove(FileTree::ID);
        let expanded = expanded.and_then(|expanded| Vec::deserialize(expanded).ok());
        Session {
            panes: BTreeMap::from_iter(panes),
            split_tree: self.layout.clone(),
            active_pane_id: self.active_pane.clone(),
            left_sidebar: self.left.state(),
            right_sidebar: self.right.state(),
            expanded_folders: expanded.unwrap_or_default(),
            panels,
            recent_command_ids: self.recent_commands.clone(),
            quick_finder_preview: self.shows_note_preview,
        }
    }

    fn session_changed(&mut self, cx: &mut Context<Self>) {
        self.has_new_session = true;
        if self.session_writer.is_some() {
            return;
        }
        self.session_writer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SESSION_DELAY).await;
                let Ok(written) = this.update(cx, |this, cx| this.write_session(cx)) else {
                    return;
                };
                written.await;
                let is_done = this.update(cx, |this, _| {
                    if !this.has_new_session {
                        this.session_writer = None;
                    }
                    !this.has_new_session
                });
                if is_done.unwrap_or(true) {
                    return;
                }
            }
        }));
    }

    fn write_session(&mut self, cx: &mut Context<Self>) -> Task<()> {
        self.has_new_session = false;
        let session = self.session(cx);
        let vault = self.vault.read(cx).vault().clone();
        cx.background_spawn(async move {
            if let Err(error) = session.write(&vault) {
                log::error!("could not save the session: {error:#}");
            }
        })
    }

    pub fn show_toast(&self, toast: Toast, cx: &mut App) {
        self.replace_toast(None, toast, cx);
    }

    /// Shows a toast in place of an earlier one about the same thing.
    pub fn replace_toast(&self, earlier: Option<ToastId>, toast: Toast, cx: &mut App) -> ToastId {
        self.toasts.update(cx, |toasts, cx| {
            if let Some(earlier) = earlier {
                toasts.dismiss(earlier, cx);
            }
            toasts.show(toast, cx)
        })
    }

    /// Takes a toast away whose matter is settled.
    pub fn dismiss_toast(&self, toast: ToastId, cx: &mut App) {
        self.toasts
            .update(cx, |toasts, cx| toasts.dismiss(toast, cx));
    }

    /// Tells people with a screen reader what others see somewhere in the window.
    pub fn say(&self, words: impl Into<SharedString>, cx: &mut App) {
        self.toasts.update(cx, |toasts, cx| toasts.say(words, cx));
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        let unsaved = self.vault.update(cx, |vault, cx| vault.flush_all(cx));
        cx.spawn(async move |this, cx| {
            let words = match unsaved.await.is_empty() {
                true => tr!("Saved"),
                false => tr!("Not saved"),
            };
            this.update(cx, |this, cx| this.say(words, cx)).ok();
        })
        .detach();
    }

    /// Says that something failed, and logs it.
    pub fn report(&self, title: impl Into<Name>, error: &dyn std::fmt::Display, cx: &mut App) {
        let title = title.into();
        log::error!("{}: {error}", title.in_language(Language::English));
        self.show_toast(failure_toast(title.text(), error), cx);
    }

    /// Goes on with the result of a task, or shows why it failed.
    pub(crate) fn then<R: 'static, E: std::fmt::Display + 'static>(
        &self,
        task: Task<Result<R, E>>,
        failure: Text,
        window: &Window,
        cx: &mut Context<Self>,
        next: impl FnOnce(&mut Self, R, &mut Window, &mut Context<Self>) + 'static,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| match result {
                Ok(value) => next(this, value, window, cx),
                Err(error) => this.report(failure, &error, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Tells the user while a file of the vault's configuration cannot be read or written.
    fn report_failures<T: SettingsFile + Send + 'static>(
        store: &Entity<SettingsStore<T>>,
        title: Text,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let mut shown: Option<(SharedString, ToastId)> = None;
        let subscription = cx.observe(store, move |this, store, cx| {
            let failure = store.read(cx).failure().cloned();
            if shown.as_ref().map(|(failure, _)| failure) == failure.as_ref() {
                return;
            }
            let old = shown.take();
            shown = this.toasts.update(cx, |toasts, cx| {
                if let Some((_, toast)) = old {
                    toasts.dismiss(toast, cx);
                }
                let failure = failure?;
                log::error!("{}: {failure}", title.in_language(Language::English));
                let toast = toasts.show(failure_toast(title, &failure), cx);
                Some((failure, toast))
            });
        });
        if store.read(cx).failure().is_some() {
            store.update(cx, |_, cx| cx.notify());
        }
        subscription
    }

    fn change_font_size(&self, change: impl Fn(f32) -> f32, cx: &mut Context<Self>) {
        let size = FontSize::clamped(change(look::note_font_size(cx)).into());
        self.change_settings(
            move |settings| settings.appearance.editor_font_size = size,
            cx,
        );
    }

    fn set_color_scheme(&self, scheme: ColorScheme, cx: &mut Context<Self>) {
        self.change_settings(
            move |settings| settings.appearance.color_scheme = scheme,
            cx,
        );
    }

    pub(crate) fn change_settings(
        &self,
        change: impl Fn(&mut VaultSettings) + Send + Sync + 'static,
        cx: &mut Context<Self>,
    ) {
        let settings = self.vault.read(cx).config().read(cx).settings.clone();
        settings.update(cx, |settings, cx| settings.update(change, cx));
    }
}

/// Files that only the app that made them can show, and that other programs open as raw text.
fn is_foreign(path: &VaultPath) -> bool {
    let extension = path.split_extension().1;
    extension.is_some_and(|extension| extension.eq_ignore_ascii_case("base"))
}

fn failure_toast(title: impl Into<SharedString>, error: &dyn std::fmt::Display) -> Toast {
    Toast::new(ToastKind::Error, title).description(sentence(error.to_string()))
}

/// Errors are written as parts of a sentence.
pub(crate) fn sentence(mut text: String) -> String {
    if let Some(first) = text.chars().next() {
        text.replace_range(..first.len_utf8(), &first.to_uppercase().to_string());
    }
    if !text.ends_with('.') {
        text.push('.');
    }
    text
}

impl Focusable for Workspace {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.pane().focus_handle(cx)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let is_left_moving = self.left.slide.advance(now);
        let is_right_moving = self.right.slide.advance(now);
        let is_pane_moving = self.advance_arriving(cx);
        if is_left_moving || is_right_moving || is_pane_moving {
            window.request_animation_frame();
        }
        let left = self.render_left(window, cx);
        let right = self.render_right(window, cx);
        let is_over = |side| self.goes_over_note(side, window, cx);
        let is_left_over = left.is_some() && is_over(Side::Left);
        let is_right_over = right.is_some() && is_over(Side::Right);
        let (left, left_over) = if is_left_over {
            let over = left.map(|left| self.over_note(Side::Left, left.into_any_element(), cx));
            (None, over)
        } else {
            (left, None)
        };
        let (right, right_over) = if is_right_over {
            let over = right.map(|right| self.over_note(Side::Right, right.into_any_element(), cx));
            (None, over)
        } else {
            (right, None)
        };
        // The tabs of several panes are over their own notes.
        let top_bar = (!self.is_split()).then(|| {
            let tabs = self.pane().update(cx, |pane, cx| {
                pane.tabs_with_button(self.is_writing, true, true, cx)
            });
            window_bar(self.all_ends(window, cx), tabs, cx)
        });
        let (top_bar, page_top) = top_bar.unzip();
        let status_bar = self.render_status_bar();
        let has_right_panels = self.right.has_panels();
        let this: WeakEntity<Self> = cx.weak_entity();
        let measure = canvas(
            move |bounds, _, cx| {
                this.update(cx, |this, _| this.bounds = bounds).ok();
            },
            |_, (), _, _| {},
        );
        let main = sheet(cx).when(!look::shows_window_picture(Hook::AppMain, cx), |main| {
            main.bg(look::page_color(cx))
        });
        let mut main = cx.theme().refine(main, Hook::AppMain);
        let paint = PagePaint::take(&mut main, window.rem_size());
        let main = main.relative();
        let page_left = self.page_left(window, cx);
        let main = if has_plain_page(cx) {
            let pages = self.pages.clone();
            let single = page_top.map(|top| pages.place(top));
            paint.shapes_of(main, page_left, pages).children(single)
        } else {
            paint.box_of(main, page_left)
        };
        let theme = cx.theme();
        let shell = theme.refine(div(), Hook::AppShell);
        theme
            .refine(shell, Hook::AppContent)
            .key_context("Workspace")
            .on_modifiers_changed(cx.listener(|this, _, window, cx| {
                this.note_hover
                    .update(cx, |hover, cx| hover.modifiers_changed(window, cx));
            }))
            .size_full()
            .relative()
            .flex()
            .children(theme_picture(Hook::AppShell, cx))
            .children(self.render_material(cx))
            .when(is_left_over || is_right_over, |workspace| {
                workspace
                    .capture_action(cx.listener(|this, _: &KeepPrimarySelection, window, cx| {
                        if this.pane().focus_handle(cx).contains_focused(window, cx) {
                            cx.stop_propagation();
                            this.hide_over_note(window, cx);
                        }
                    }))
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" && !this.modals.read(cx).is_open() {
                            this.hide_over_note(window, cx);
                        }
                    }))
            })
            .on_action(cx.listener(Self::new_note))
            .on_action(cx.listener(Self::new_folder))
            .on_action(cx.listener(Self::duplicate))
            .on_action(cx.listener(Self::move_to_trash))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                this.toggle_sidebar(Side::Left, window, cx);
            }))
            .when(has_right_panels, |workspace| {
                workspace.on_action(cx.listener(|this, _: &ToggleRightSidebar, window, cx| {
                    this.toggle_sidebar(Side::Right, window, cx);
                }))
            })
            .on_action(cx.listener(|this, OpenFile(path): &OpenFile, window, cx| {
                this.open_path(path.clone(), None, window, cx);
            }))
            .on_action(cx.listener(|this, ShowPanel(id): &ShowPanel, window, cx| {
                this.show_panel(id, window, cx);
            }))
            .on_action(
                cx.listener(|this, RunCommand(id): &RunCommand, window, cx| {
                    this.run_command(id, window, cx);
                }),
            )
            // Notes do this on their own while the keyboard is in them.
            .on_action(cx.listener(|this, _: &ToggleReading, _, cx| {
                if let Some(note) = this.pane().read(cx).active_note() {
                    note.update(cx, |note, cx| note.toggle_mode(NoteMode::Reading, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSource, _, cx| {
                if let Some(note) = this.pane().read(cx).active_note() {
                    note.update(cx, |note, cx| note.toggle_mode(NoteMode::Source, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &GoBack, window, cx| {
                this.go(Step::Back, window, cx);
            }))
            .on_action(cx.listener(|this, _: &GoForward, window, cx| {
                this.go(Step::Forward, window, cx);
            }))
            .on_action(cx.listener(Self::rename))
            .on_action(cx.listener(Self::show_recovered))
            .on_action(cx.listener(|this, _: &OpenCommandPalette, window, cx| {
                this.open_command_palette(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenQuickSwitcher, window, cx| {
                this.open_quick_switcher(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SearchVault, window, cx| {
                this.show_panel(VaultSearch::ID, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FilterSearch, window, cx| {
                this.show_panel(VaultSearch::ID, window, cx);
                if let Some(search) = this.panel::<VaultSearch>() {
                    search.update(cx, VaultSearch::open_options);
                }
            }))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::close_active_tab))
            .on_action(cx.listener(Self::open_vault_switcher))
            .on_action(cx.listener(|this, _: &CloseOtherTabs, window, cx| {
                this.close_other_tabs(0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTabsToRight, window, cx| {
                let from = this.pane().read(cx).active_index();
                this.close_other_tabs(from, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TogglePinnedTab, _, cx| {
                this.pane().clone().update(cx, Pane::toggle_pinned);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebarViewMenu, _, cx| {
                let is_on = !this.has_view_menu(cx);
                let change =
                    move |all: &mut VaultSettings| all.appearance.sidebar_view_menu = is_on;
                this.change_settings(change, cx);
            }))
            .when(cx.has_global::<DeviceConfig>(), |workspace| {
                workspace.on_action(cx.listener(|_, _: &ToggleWritingMode, _, cx| {
                    look::toggle_writing_mode(cx);
                }))
            })
            .on_action(cx.listener(|this, _: &ReopenTab, window, cx| this.reopen_tab(window, cx)))
            .on_action(cx.listener(|this, _: &NextTab, window, cx| {
                this.pane()
                    .clone()
                    .update(cx, |pane, cx| pane.activate_next(1, window, cx));
            }))
            .on_action(cx.listener(|this, _: &PreviousTab, window, cx| {
                this.pane()
                    .clone()
                    .update(cx, |pane, cx| pane.activate_next(-1, window, cx));
            }))
            .on_action(cx.listener(|this, _: &NextRecentTab, window, cx| {
                this.pane()
                    .clone()
                    .update(cx, |pane, cx| pane.activate_recent(1, window, cx));
            }))
            .on_action(cx.listener(|this, _: &PreviousRecentTab, window, cx| {
                this.pane()
                    .clone()
                    .update(cx, |pane, cx| pane.activate_recent(-1, window, cx));
            }))
            .on_action(cx.listener(|this, _: &SplitRight, window, cx| {
                this.split(SplitDirection::Horizontal, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitDown, window, cx| {
                this.split(SplitDirection::Vertical, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveTabToNextPane, window, cx| {
                let from = this.active_pane.clone();
                let Some(tab) = this.pane().read(cx).active_tab_id().cloned() else {
                    return;
                };
                let to = this.next_pane().unwrap_or_else(|| {
                    this.add_split(SplitDirection::Horizontal, SplitSide::After, window, cx);
                    this.active_pane.clone()
                });
                this.move_tab(&from, &tab, &to, None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusNextPane, window, cx| {
                if let Some(next) = this.next_pane() {
                    this.active_pane = next;
                    window.focus(&this.pane().focus_handle(cx), cx);
                    this.active_changed(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusSidebar, window, cx| {
                this.show_panel(FileTree::ID, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenToSide, window, cx| {
                if let Some(path) = this.target(window, cx) {
                    this.open_to_side(path, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenAsNote, window, cx| {
                let path = this.target_file(window, cx);
                if let Some(location) = path.and_then(|path| Self::text_location(&path, cx)) {
                    this.open(location, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AddToVault, window, cx| {
                this.add_to_vault(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealInFinder, window, cx| {
                let location = this.target_on_disk(window, cx);
                let vault = this.vault.read(cx).vault();
                cx.reveal_path(&location.unwrap_or_else(|| vault.location().to_owned()));
            }))
            .on_action(cx.listener(|this, _: &CopyPath, window, cx| {
                let path = this.target(window, cx).map(|path| path.to_string());
                let path = path.or_else(|| {
                    let outside = this.target_on_disk(window, cx)?;
                    Some(outside.display().to_string())
                });
                if let Some(path) = path {
                    cx.write_to_clipboard(ClipboardItem::new_string(path));
                }
            }))
            .on_action(cx.listener(|this, _: &CopyFullPath, window, cx| {
                if let Some(location) = this.target_on_disk(window, cx) {
                    let text = location.display().to_string();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }))
            .on_action(cx.listener(|this, _: &IncreaseFontSize, _, cx| {
                this.change_font_size(|size| size + 1., cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.change_font_size(|size| size - 1., cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| {
                let size = VaultSettings::default().appearance.editor_font_size;
                this.change_settings(
                    move |settings| settings.appearance.editor_font_size = size,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &UseLightAppearance, _, cx| {
                this.set_color_scheme(ColorScheme::Light, cx);
            }))
            .on_action(cx.listener(|this, _: &UseDarkAppearance, _, cx| {
                this.set_color_scheme(ColorScheme::Dark, cx);
            }))
            .on_action(cx.listener(|this, _: &UseSystemAppearance, _, cx| {
                this.set_color_scheme(ColorScheme::System, cx);
            }))
            .on_drag_move(cx.listener(Self::drag_pane_border))
            .on_drag_move(cx.listener(Self::drag_sidebar_border))
            .children(left)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .child(
                        main.occlude()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .flex_col()
                            .children(theme_picture(Hook::AppMain, cx))
                            .children(top_bar)
                            .child(
                                div().flex_1().min_h_0().flex().child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .relative()
                                                .flex_1()
                                                .min_h_0()
                                                .child(measure.absolute().size_full())
                                                .child(self.render_layout(&self.layout, cx)),
                                        )
                                        .children(status_bar),
                                ),
                            ),
                    )
                    .children(right),
            )
            .children(left_over)
            .child(self.render_lead(window, cx))
            .children(right_over)
            .children(self.render_sidebar_edge(Side::Left, window, cx))
            .children(self.render_sidebar_edge(Side::Right, window, cx))
            .children(self.layers.clone())
            .child(self.note_hover.clone())
            .child(self.dialogs(cx))
            .child(self.menu.clone())
            .child(self.toasts.clone())
    }
}
