use std::{
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use editor::actions::KeepPrimarySelection;
use gpui::{
    Action, AnyElement, App, AppContext, Context, CursorStyle, Div, DragMoveEvent, Entity,
    InteractiveElement, IntoElement, ParentElement, Pixels, Refineable, SharedString,
    StatefulInteractiveElement, Styled, Subscription, TextRun, Window, black, div, font,
    prelude::FluentBuilder, px, relative,
};
use serde_json::Value;
use settings_ui::{VaultGroups, open_settings};
use theme::Hook;
use ui::{
    Button, ContextMenu, Icon, IconName, IconSize, Label, LabelSize, ListRow, ListRowKind,
    MenuItem, PopUpButton, Popover, SegmentedControl, ThemeContext, Tone, has_picture,
    rems_from_px, theme_picture, title_bar_area,
};

use super::{
    Workspace,
    layout::NoPreview,
    slide::Slide,
    top_bar::{TOP_BAR_HEIGHT, TOP_BAR_PADDING},
};
use crate::{
    actions::{
        CreateVault, OpenRecentVault, OpenSettings, OpenVault, ShowPanel, ToggleSidebarViewMenu,
    },
    app_state::AppStore,
    commands::Commands,
    file_tree::FileTree,
    look,
    panel::{OpenPanel, Panel, PanelBadge, PanelEvent, PanelHandle, PanelKind, PanelKinds, Side},
    registry::Registered,
    session::SidebarState,
    sidebar_link::{SidebarLink, SidebarLinks},
};

/// The space around the rows of a sidebar.
pub(super) const SIDEBAR_PADDING: Pixels = px(12.);
/// The most that the buttons of the window take of the row at the top of the right page.
const WINDOW_BUTTONS_WIDTH: Pixels = px(120.);
/// How wide the edge of a sidebar is for the pointer.
const EDGE_WIDTH: Pixels = px(12.);
/// How much of that lies over the end of the note, where its scrollbar is.
const EDGE_OVER_NOTE: Pixels = px(3.);

/// A window that leaves less than this beside a sidebar puts the sidebar over the note.
const LEAST_NOTE: Pixels = px(600.);
/// The least width of a note beside the right sidebar.
const LEAST_BESIDE: Pixels = px(400.);
/// What a field in the sidebar draws around itself, which the scrolled part would cut off.
const FOCUS_RING: Pixels = px(3.);

/// The widths of the right sidebar. The left one can be narrower.
const WIDTHS: Range<f32> = 240.0..520.;
/// The least width of the left sidebar where the buttons over it leave room.
const LEAST_LEFT: Pixels = px(180.);
/// What the list of the notes is called next to the other views.
const FILES: &str = "Files";
/// How many vaults the menu of the sidebar names.
const MOST_VAULTS: usize = 6;

/// The panels at one side of the window, of which one shows.
pub(crate) struct Sidebar {
    /// Names the panel that the user chose, also while it is not there.
    stored: SidebarState,
    /// Whether it is open while the sidebars are set aside, in place of what the session says.
    open_for_now: Option<bool>,
    pub(super) slide: Slide,
    panels: Vec<ShownPanel>,
}

struct ShownPanel {
    kind: Rc<PanelKind>,
    panel: Rc<dyn PanelHandle>,
    badge: Option<ShownBadge>,
    _events: Subscription,
}

struct ShownBadge {
    badge: Entity<PanelBadge>,
    _changes: Subscription,
}

impl ShownBadge {
    fn new(badge: Entity<PanelBadge>, cx: &mut Context<Workspace>) -> Self {
        Self {
            _changes: cx.observe(&badge, |_, _, cx| cx.notify()),
            badge,
        }
    }

    fn text(&self, cx: &App) -> Option<SharedString> {
        self.badge.read(cx).0.clone()
    }
}

pub(super) struct ShownLink {
    link: Rc<SidebarLink>,
    badge: Option<ShownBadge>,
}

impl ShownPanel {
    /// The title and the badge, which screen readers say too.
    fn label(&self, cx: &App) -> SharedString {
        let title = self.kind.title();
        match self.badge.as_ref().and_then(|badge| badge.text(cx)) {
            Some(badge) => format!("{title}, {badge}").into(),
            None => title.clone(),
        }
    }
}

/// A view that the user chooses in the left sidebar, or a [`SidebarLink`] between them.
pub(super) struct SidebarView {
    pub id: Arc<str>,
    pub title: SharedString,
    pub icon: IconName,
    pub badge: Option<SharedString>,
    pub is_shown: bool,
    pub action: Box<dyn Action>,
}

#[derive(Clone)]
pub(super) struct SidebarBorder(Side);

impl Sidebar {
    pub fn new(stored: SidebarState) -> Self {
        Self {
            stored,
            open_for_now: None,
            slide: Slide::default(),
            panels: Vec::new(),
        }
    }

    pub fn state(&self) -> SidebarState {
        self.stored.clone()
    }

    pub fn is_open(&self) -> bool {
        self.open_for_now.unwrap_or(!self.stored.collapsed) && self.has_panels()
    }

    /// How much of it is in sight, from 0 to 1.
    pub fn shown_part(&self) -> f32 {
        if self.has_panels() {
            self.slide.shown(self.is_open())
        } else {
            0.0
        }
    }

    /// What happens while the sidebars are set aside does not reach the session.
    fn set_open(&mut self, is_open: bool, cx: &App) {
        let was_open = self.is_open();
        if was_open != is_open && !cx.reduce_motion() {
            self.slide.start(was_open, cx.background_executor().now());
        }
        match &mut self.open_for_now {
            Some(open) => *open = is_open,
            None => self.stored.collapsed = !is_open,
        }
    }

    pub fn has_panels(&self) -> bool {
        !self.panels.is_empty()
    }

    pub fn width(&self) -> Pixels {
        px(self.stored.width.clamp(WIDTHS.start, WIDTHS.end))
    }

    pub fn kinds(&self) -> impl Iterator<Item = &Rc<PanelKind>> {
        self.panels.iter().map(|shown| &shown.kind)
    }

    pub(super) fn panels(&self) -> impl Iterator<Item = &Rc<dyn PanelHandle>> {
        self.panels.iter().map(|shown| &shown.panel)
    }

    /// The panels with what the user reads where one is chosen.
    pub fn choices(&self, cx: &App) -> impl Iterator<Item = (&Rc<PanelKind>, SharedString)> {
        let panels = self.panels.iter();
        panels.map(|shown| (&shown.kind, shown.label(cx)))
    }

    /// The views of the left sidebar: the notes, with the sections beside them, and each panel that
    /// takes their place.
    fn views(&self, cx: &App) -> impl Iterator<Item = SidebarView> {
        let shown = self.in_place_of_sections().map(|shown| shown.kind.id());
        self.panels.iter().filter_map(move |panel| {
            let kind = &panel.kind;
            let is_files = **kind.id() == *FileTree::ID;
            if kind.is_section() && !is_files {
                return None;
            }
            Some(SidebarView {
                id: kind.id().clone(),
                title: if is_files {
                    FILES.into()
                } else {
                    kind.title().clone()
                },
                icon: kind.icon(),
                badge: panel.badge.as_ref().and_then(|badge| badge.text(cx)),
                action: Box::new(ShowPanel(kind.id().clone())),
                is_shown: match shown {
                    Some(shown) => shown == kind.id(),
                    None => is_files,
                },
            })
        })
    }

    pub(super) fn states(&self, cx: &App) -> impl Iterator<Item = (Arc<str>, Value)> {
        let states = self.panels.iter().map(|shown| {
            let state = shown.panel.state(cx);
            (shown.kind.id().clone(), state)
        });
        states.filter(|(_, state)| !state.is_null())
    }

    fn get(&self, id: &str) -> Option<&ShownPanel> {
        self.panels.iter().find(|shown| **shown.kind.id() == *id)
    }

    fn shown(&self) -> Option<&ShownPanel> {
        let chosen = self.stored.panel.as_deref();
        let chosen = chosen.and_then(|id| self.get(id));
        let mut panels = self.panels.iter();
        chosen
            .or_else(|| panels.find(|shown| shown.kind.is_section()))
            .or_else(|| self.panels.first())
    }

    /// The panel that the user chose and that fills the sidebar below the choices, as a search does.
    fn in_place_of_sections(&self) -> Option<&ShownPanel> {
        self.shown().filter(|shown| !shown.kind.is_section())
    }

    /// The id of the panel that shows, or would show in a closed sidebar.
    pub fn shown_id(&self) -> Option<&Arc<str>> {
        Some(self.shown()?.kind.id())
    }
}

impl Workspace {
    pub(super) fn sidebar(&self, side: Side) -> &Sidebar {
        match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        }
    }

    fn sidebar_mut(&mut self, side: Side) -> &mut Sidebar {
        match side {
            Side::Left => &mut self.left,
            Side::Right => &mut self.right,
        }
    }

    pub(super) fn panels(&self) -> impl Iterator<Item = &Rc<dyn PanelHandle>> {
        self.left.panels().chain(self.right.panels())
    }

    /// The panel of this type.
    pub fn panel<P: Panel>(&self) -> Option<Entity<P>> {
        self.panels().find_map(|panel| panel.downcast())
    }

    pub(super) fn focused_panel(&self, window: &Window, cx: &App) -> Option<&Rc<dyn PanelHandle>> {
        let sections = self.left.panels.iter();
        let sections = sections.filter(|shown| shown.kind.is_section());
        let shown = [&self.left, &self.right].into_iter();
        let shown = shown.filter_map(Sidebar::shown).chain(sections);
        let mut shown = shown.map(|shown| &shown.panel);
        shown.find(|panel| panel.focus_handle(cx).contains_focused(window, cx))
    }

    /// Shows a panel in its sidebar without moving the focus.
    pub(super) fn reveal_panel(&mut self, id: &str, cx: &mut Context<Self>) {
        for side in [Side::Left, Side::Right] {
            let sidebar = self.sidebar_mut(side);
            let Some(found) = sidebar.get(id) else {
                continue;
            };
            sidebar.stored.panel = Some(found.kind.id().clone());
            sidebar.set_open(true, cx);
            self.session_changed(cx);
            cx.notify();
        }
    }

    /// Moves the focus from a panel to the note. The files come back when the panel took their place.
    /// The panel may be the caller, so this waits until it can be read.
    pub fn leave_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |this, window, cx| {
            let shown = this.left.in_place_of_sections();
            let focus = shown.map(|shown| shown.panel.focus_handle(cx));
            if focus.is_some_and(|focus| focus.contains_focused(window, cx)) {
                this.left.stored.panel = Some(FileTree::ID.into());
                this.session_changed(cx);
                cx.notify();
            }
            this.focus_active(window, cx);
        });
    }

    /// Shows a panel and moves the focus into it. Does nothing when no panel has the id.
    pub fn show_panel(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_panel(id, cx);
        let found = self.left.get(id).or_else(|| self.right.get(id));
        if let Some(panel) = found.map(|found| found.panel.clone()) {
            panel.focus(window, cx);
        }
    }

    pub(super) fn toggle_sidebar(
        &mut self,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focused = self.focused_panel(window, cx);
        let has_focus = focused.is_some_and(|focused| {
            let mut own = self.sidebar(side).panels();
            own.any(|panel| Rc::ptr_eq(panel, focused))
        });
        let sidebar = self.sidebar_mut(side);
        let was_open = sidebar.is_open();
        sidebar.set_open(!was_open, cx);
        if was_open && has_focus {
            self.focus_active(window, cx);
        }
        self.session_changed(cx);
        cx.notify();
    }

    /// Sets the sidebars aside when the user starts to write, and brings them back after that. Until
    /// then each of them comes when the user asks for it.
    pub(super) fn follow_writing_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_writing = look::is_writing(cx);
        if self.is_writing == is_writing {
            return;
        }
        let had_focus = self.focused_panel(window, cx).is_some();
        self.is_writing = is_writing;
        self.set_sidebars_aside();
        if is_writing && had_focus {
            self.focus_active(window, cx);
        }
        for (pane, _) in self.panes.values() {
            pane.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Sets the sidebars aside where the window has no room for them beside a note. One that the user
    /// asks for then lies over the note.
    pub(super) fn follow_width(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let width = window.viewport_size().width;
        let is_narrow = width < self.left_width(window, cx) + cx.theme().metrics.scaled(LEAST_NOTE);
        if self.is_narrow == is_narrow {
            return;
        }
        let had_focus = self.focused_panel(window, cx).is_some();
        self.is_narrow = is_narrow;
        self.set_sidebars_aside();
        if is_narrow && had_focus {
            self.focus_active(window, cx);
        }
        cx.notify();
    }

    fn set_sidebars_aside(&mut self) {
        let is_open = (self.is_writing || self.is_narrow).then_some(false);
        for sidebar in [&mut self.left, &mut self.right] {
            sidebar.open_for_now = is_open;
            sidebar.slide.stop();
        }
    }

    /// Hides what lies over the note once the user opened one from there.
    pub(super) fn uncover_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_narrow && self.left.is_open() {
            self.toggle_sidebar(Side::Left, window, cx);
        }
    }

    /// Hides the sidebars that lie over the note, and leaves those beside it.
    pub(super) fn hide_over_note(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for side in [Side::Left, Side::Right] {
            if self.is_over_note(side, window, cx) {
                self.toggle_sidebar(side, window, cx);
            }
        }
    }

    /// Whether a sidebar is open over the note instead of beside it.
    pub(super) fn is_over_note(&self, side: Side, window: &Window, cx: &App) -> bool {
        self.sidebar(side).is_open() && self.goes_over_note(side, window, cx)
    }

    /// Whether a sidebar that opens now has no room beside the note.
    pub(super) fn goes_over_note(&self, side: Side, window: &Window, cx: &App) -> bool {
        match side {
            Side::Left => self.is_narrow,
            Side::Right => {
                let left = if self.left.is_open() && !self.is_narrow {
                    self.left_width(window, cx)
                } else {
                    Pixels::ZERO
                };
                let least = cx.theme().metrics.scaled(LEAST_BESIDE);
                window.viewport_size().width < left + self.right.width() + least
            }
        }
    }

    /// Puts a sidebar over the note. A click beside it hides it.
    pub(super) fn over_note(
        &self,
        side: Side,
        content: AnyElement,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let hide = cx.listener(move |this, _, window, cx| {
            if this.sidebar(side).is_open() {
                this.toggle_sidebar(side, window, cx);
            }
        });
        let page = div()
            .absolute()
            .top_0()
            .h_full()
            .max_w_full()
            .flex()
            .shadow(theme.modal_shadow().to_vec())
            // `escape` in a field of the sidebar only leaves the field.
            .on_action(|_: &KeepPrimarySelection, _, _| {});
        let page = match side {
            Side::Left => page.left_0().bg(theme.colors.sidebar),
            Side::Right => page.right_0(),
        };
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("beside-sidebar")
                    .occlude()
                    .size_full()
                    .bg(black().opacity(0.13 * self.sidebar(side).shown_part()))
                    .on_click(hide),
            )
            .child(page.child(content))
    }

    /// Whether a menu chooses the view of the left sidebar, in the place of a button for each.
    pub(super) fn has_view_menu(&self, cx: &App) -> bool {
        let settings = self.vault.read(cx).config().read(cx).settings.read(cx);
        settings.get().appearance.sidebar_view_menu
    }

    pub(super) fn left_width(&self, window: &Window, cx: &App) -> Pixels {
        let width = cx.theme().metrics.scaled(px(self.left.stored.width));
        self.fit_left(width, window, cx)
    }

    /// The nearest width that the left sidebar can have. It ends after the buttons over it at the
    /// earliest.
    fn fit_left(&self, width: Pixels, window: &Window, cx: &App) -> Pixels {
        let least = self.sidebar_bar_width(window, cx).max(LEAST_LEFT);
        width.max(least).min(px(WIDTHS.end).max(least))
    }

    /// The views of the left sidebar with the links between them. The mark of a link whose tab shows
    /// takes the place of the one of the notes.
    pub(super) fn sidebar_views(&self, cx: &App) -> Vec<SidebarView> {
        let mut views: Vec<_> = self.left.views(cx).collect();
        let kind = self.pane().read(cx).active_kind();
        for ShownLink { link, badge } in &self.links {
            let Some(command) = Commands::get(link.command(), cx) else {
                continue;
            };
            let is_shown = kind == Some(link.kind());
            if is_shown && let Some(files) = views.iter_mut().find(|view| *view.id == *FileTree::ID)
            {
                files.is_shown = false;
            }
            let before = link.panel_before();
            let before = before.and_then(|id| views.iter().position(|view| view.id == *id));
            let view = SidebarView {
                id: link.id().clone(),
                title: link.title().clone(),
                icon: link.icon(),
                badge: badge.as_ref().and_then(|badge| badge.text(cx)),
                is_shown,
                action: command.action().boxed_clone(),
            };
            views.insert(before.map_or(views.len(), |index| index + 1), view);
        }
        views
    }

    /// A button for each view, of which the first goes back to the notes.
    fn render_views(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.has_view_menu(cx) {
            return None;
        }
        let rows = self.sidebar_views(cx).into_iter().map(|view| {
            let name = gpui::ElementId::Name(format!("view-{}", view.id).into());
            let row = ListRow::new(name, view.title);
            let row = match view.badge {
                Some(badge) => row.end(Label::new(badge).size(LabelSize::Small).tone(Tone::Muted)),
                None => row,
            };
            row.kind(ListRowKind::Navigation)
                .icon(view.icon)
                .selected(view.is_shown)
                .on_click(move |_, window, cx| {
                    window.dispatch_action(view.action.boxed_clone(), cx);
                })
        });
        let rows = cx
            .theme()
            .refine(div(), Hook::AppRibbon)
            .debug_selector(|| "views".into())
            .flex()
            .flex_col()
            .children(rows);
        Some(
            ContextMenu::new("views-menu", |menu, _, cx| {
                menu.item(Commands::menu_item(&ToggleSidebarViewMenu, cx))
            })
            .flex_none()
            .pb(rems_from_px(16.))
            .child(rows),
        )
    }

    fn render_sections(&self, cx: &App) -> Vec<AnyElement> {
        if let Some(shown) = self.left.in_place_of_sections() {
            let panel = div()
                .debug_selector(|| "panel-in-sidebar".into())
                .flex_1()
                .min_h_0()
                .child(shown.panel.view());
            return vec![panel.into_any_element()];
        }
        const MOST: f32 = 0.4;
        const LEAST: f32 = 160.;
        let sections = self.left.panels.iter();
        let sections = sections.filter(|panel| panel.kind.is_section());
        let sections = sections.map(|panel| (panel, panel.panel.section_height(cx)));
        let (fixed, filling): (Vec<_>, Vec<_>) = sections.partition(|(_, height)| height.is_some());
        let sections = fixed.into_iter().chain(filling);
        let sections = sections.filter_map(|(panel, height)| {
            if height == Some(Pixels::ZERO) {
                return None;
            }
            let title = Label::new(panel.kind.title().clone());
            let title = div()
                .flex_none()
                .px(rems_from_px(10.))
                .pb(rems_from_px(8.))
                .child(title.size(LabelSize::Small).tone(Tone::Muted));
            let section = div().flex().flex_col().min_h_0().child(title);
            let content = div().min_h_0().child(panel.panel.view());
            Some(match height {
                Some(height) => section
                    .flex_none()
                    .max_h(relative(MOST))
                    .pb(rems_from_px(24.))
                    .child(content.h(height))
                    .into_any_element(),
                None => section
                    .flex_1()
                    .min_h(rems_from_px(LEAST))
                    .child(content.flex_1())
                    .into_any_element(),
            })
        });
        sections.collect()
    }

    /// The name of the vault, with a menu for what is about all of it.
    fn render_vault(&self, cx: &App) -> impl IntoElement + use<> {
        let vault = self.vault.read(cx).vault().location().to_owned();
        let name = vault.file_name().unwrap_or_default();
        let name: SharedString = name.to_string_lossy().into_owned().into();
        let face = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(rems_from_px(8.))
            .child(div().flex_1().min_w_0().child(Label::new(name.clone())))
            .child(
                Icon::new(IconName::CaretUpDown)
                    .size(IconSize::Small)
                    .color(cx.theme().colors.text_muted),
            );
        let button = Button::content("vault", format!("{name}, vault"), face);
        let menu = Popover::menu(button, move |menu, _, cx| {
            const PLACES: [&str; 3] = ["sync.open-deleted", "marketplace.open", "import.obsidian"];
            let menu = vaults_by_group(menu, &vault, &name, cx);
            let all = MenuItem::new("All Vaults…", |_, cx| {
                cx.defer(|cx| open_settings(Some(settings::Page::Vaults.id()), cx));
            });
            let menu = menu
                .separator()
                .item(all)
                .item(Commands::menu_item(&OpenVault, cx))
                .item(Commands::menu_item(&CreateVault, cx))
                .separator();
            let places = PLACES.iter().filter_map(|id| Commands::get(id, cx));
            places
                .fold(menu, |menu, command| menu.item(command.menu_item()))
                .item(Commands::menu_item(&OpenSettings, cx))
        });
        div()
            .debug_selector(|| "vault-menu".into())
            .flex_none()
            .pt(rems_from_px(8.))
            .child(menu.fills_width())
    }

    /// Makes the panels that came, and lets go of those that went. Their state stays.
    pub(super) fn follow_panels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let kinds = PanelKinds::all(cx).to_vec();
        let had_focus = self.focused_panel(window, cx).is_some();
        for side in [Side::Left, Side::Right] {
            let states: Vec<_> = self.sidebar(side).states(cx).collect();
            self.panel_states.extend(states);
            let mut old = std::mem::take(&mut self.sidebar_mut(side).panels);
            let mut panels = Vec::with_capacity(kinds.len());
            for kind in kinds.iter().filter(|kind| kind.side() == side) {
                let known = old.iter().position(|shown| Rc::ptr_eq(&shown.kind, kind));
                panels.push(match known {
                    Some(index) => old.swap_remove(index),
                    None => self.open_panel(kind.clone(), window, cx),
                });
            }
            self.sidebar_mut(side).panels = panels;
        }
        if had_focus && self.focused_panel(window, cx).is_none() {
            self.focus_active(window, cx);
        }
        self.tell_active(window, cx);
        cx.notify();
    }

    /// Takes the links that came, and lets go of those that went.
    pub(super) fn follow_links(&mut self, cx: &mut Context<Self>) {
        let mut old = std::mem::take(&mut self.links);
        for link in SidebarLinks::all(cx).to_vec() {
            let known = old.iter().position(|shown| Rc::ptr_eq(&shown.link, &link));
            let shown = match known {
                Some(index) => old.swap_remove(index),
                None => {
                    let badge = link.open_badge(&self.vault, cx);
                    let badge = badge.map(|badge| ShownBadge::new(badge, cx));
                    ShownLink { link, badge }
                }
            };
            self.links.push(shown);
        }
        cx.notify();
    }

    fn open_panel(
        &self,
        kind: Rc<PanelKind>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ShownPanel {
        let state = self.panel_states.get(kind.id()).cloned();
        let request = OpenPanel {
            state: state.unwrap_or_default(),
            vault: self.vault.clone(),
            workspace: cx.weak_entity(),
        };
        let panel = kind.open(request, window, cx);
        let this = cx.weak_entity();
        let on_event = move |event, cx: &mut App| match event {
            PanelEvent::StateChanged => {
                this.update(cx, |this, cx| this.session_changed(cx)).ok();
            }
        };
        let badge = kind.open_badge(&self.vault, cx);
        ShownPanel {
            kind,
            badge: badge.map(|badge| ShownBadge::new(badge, cx)),
            _events: panel.subscribe(cx, Box::new(on_event)),
            panel,
        }
    }

    pub(super) fn drag_sidebar_border(
        &mut self,
        event: &DragMoveEvent<SidebarBorder>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let side = event.drag(cx).0;
        let position = event.event.position.x;
        let width = match side {
            Side::Left => self.fit_left(position, window, cx) / cx.theme().metrics.scaled(px(1.)),
            Side::Right => {
                let width: f32 = (window.viewport_size().width - position).into();
                width.clamp(WIDTHS.start, WIDTHS.end)
            }
        };
        self.sidebar_mut(side).stored.width = width;
        self.session_changed(cx);
        cx.notify();
    }

    /// The place where the pointer changes the width of a sidebar. It lies over both sides of the
    /// line, which each keep the pointer to themselves.
    pub(super) fn render_sidebar_edge(
        &self,
        side: Side,
        window: &Window,
        cx: &App,
    ) -> Option<impl IntoElement + use<>> {
        let sidebar = self.sidebar(side);
        if !sidebar.is_open() || sidebar.slide.is_moving() {
            return None;
        }
        let edge = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(EDGE_WIDTH)
            .occlude()
            .cursor(CursorStyle::ResizeLeftRight);
        let edge = match side {
            Side::Left => edge
                .id("left-sidebar-border")
                .left(self.left_width(window, cx) - EDGE_WIDTH / 2.),
            Side::Right => edge
                .id("right-sidebar-border")
                .right(sidebar.width() + EDGE_OVER_NOTE - EDGE_WIDTH),
        };
        Some(edge.on_drag(SidebarBorder(side), |_, _, _, cx| cx.new(|_| NoPreview)))
    }

    /// Whether the window has its sidebars, instead of only the page that the user writes on.
    pub(super) fn has_sheets(&self) -> bool {
        !self.is_writing || self.left.is_open() || self.right.is_open()
    }

    /// What the sidebar and the space around the page are drawn on.
    pub(super) fn render_material(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        (!look::shows_window_picture(Hook::AppSidebar, cx))
            .then(|| div().absolute().inset_0().child(self.material.clone()))
    }

    /// The system's sidebar, from the top edge of the window to the bottom.
    pub(super) fn render_left(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let part = self.left.shown_part();
        if part == 0.0 {
            return None;
        }
        let width = self.left_width(window, cx);
        let content = div()
            .occlude()
            .w(width)
            .h_full()
            .flex()
            .flex_col()
            .px(SIDEBAR_PADDING)
            .pb(SIDEBAR_PADDING)
            .opacity(part)
            .child(self.render_sidebar_bar(window, cx))
            .child(
                div()
                    .id("left-sections")
                    .mx(-FOCUS_RING)
                    .px(FOCUS_RING)
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .children(self.render_views(cx))
                    .children(self.render_sections(cx)),
            )
            .child(self.render_vault(cx));
        Some(
            cx.theme()
                .refine(div(), Hook::AppSidebar)
                .relative()
                .flex_none()
                .w(width * part)
                .h_full()
                .children(theme_picture(Hook::AppSidebar, cx))
                .child(
                    div()
                        .size_full()
                        .when(self.left.slide.is_moving(), |clip| clip.overflow_hidden())
                        .child(content),
                ),
        )
    }

    /// Beside the page of the note, on a page of its own.
    pub(super) fn render_right(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let part = self.right.shown_part();
        let shown = self.right.shown().filter(|_| part > 0.0)?;
        let theme = cx.theme();
        let themed = theme
            .hook(Hook::AppRightSidebar)
            .map(|hook| hook.rest.clone());
        let has_picture_behind =
            has_picture(Hook::AppMain, cx) || look::shows_window_picture(Hook::AppMain, cx);
        let mut panel = div()
            .overflow_hidden()
            .border_l_1()
            .border_color(theme.colors.sidebar_border)
            .when(!has_picture_behind, |panel| panel.bg(look::page_color(cx)));
        panel.style().refine(&themed.unwrap_or_default());
        let width = self.right.width();
        let is_moving = self.right.slide.is_moving();
        let panel = panel
            .debug_selector(|| "right-sidebar".into())
            .occlude()
            .relative()
            .flex_none()
            .w(width)
            .h_full()
            .opacity(part)
            .child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .children(self.render_right_bar(window, cx))
                    .child(div().flex_1().min_h_0().child(shown.panel.view())),
            );
        Some(
            div()
                .relative()
                .flex_none()
                .w(width * part)
                .h_full()
                .when(is_moving, |clip| clip.overflow_hidden())
                .child(panel.absolute().top_0().right_0()),
        )
    }

    /// The titles of the right panels side by side, or in a menu when they are too long for that,
    /// and the buttons of the window, whose top right corner is here.
    fn render_right_bar(
        &self,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let choice = self.render_panel_choice(window, cx);
        // While it closes, the page of the note has them already.
        let of_window = self
            .render_window_end(window, cx)
            .filter(|_| self.right.is_open());
        if choice.is_none() && of_window.is_none() {
            return None;
        }
        let free = || title_bar_area().flex_1().h_full();
        Some(
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(TOP_BAR_HEIGHT)
                .pl(SIDEBAR_PADDING)
                .pr(TOP_BAR_PADDING)
                // A click leaves the keyboard with the note, as in the system's inspectors.
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .when(of_window.is_none(), |bar| bar.child(free()))
                .children(choice)
                .child(free())
                .children(of_window),
        )
    }

    fn render_panel_choice(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        const ID: &str = "right-panels";
        const LABEL: &str = "Right Sidebar View";
        let shown = self.right.shown_id()?;
        let selected = self.right.kinds().position(|kind| kind.id() == shown)?;
        let titles: Vec<_> = self.right.choices(cx).map(|(_, title)| title).collect();
        if titles.len() < 2 {
            return None;
        }
        let this = cx.weak_entity();
        let select = move |index: usize, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.choose_right_panel(index, window, cx))
                .ok();
        };
        let has_window_buttons = self.render_window_end(window, cx).is_some();
        let taken = if has_window_buttons {
            WINDOW_BUTTONS_WIDTH
        } else {
            Pixels::ZERO
        };
        let room = self.right.width() - SIDEBAR_PADDING - TOP_BAR_PADDING - taken;
        let choice = if segments_width(&titles, window, cx) <= room {
            let segments = SegmentedControl::new(ID, LABEL, titles, selected);
            segments.on_select(select).into_any_element()
        } else {
            let menu = PopUpButton::new(ID, LABEL, titles, selected);
            menu.on_select(select).into_any_element()
        };
        let choice = div().debug_selector(|| ID.into()).min_w_0().child(choice);
        Some(choice.into_any_element())
    }

    fn choose_right_panel(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.right.kinds().nth(index).map(|kind| kind.id().clone()) else {
            return;
        };
        let had_focus = self.right.shown().is_some_and(|shown| {
            let focus = shown.panel.focus_handle(cx);
            focus.contains_focused(window, cx)
        });
        if had_focus {
            self.show_panel(&id, window, cx);
        } else {
            self.reveal_panel(&id, cx);
        }
    }
}

/// The page of the notes, with the line and the corners that it has beside the sidebar.
pub(super) fn sheet(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .overflow_hidden()
        .border_1()
        .border_color(theme.colors.sidebar_border)
        .rounded(theme.metrics.card_radius)
}

/// At least the room that a segmented control needs for these titles.
fn segments_width(titles: &[SharedString], window: &Window, cx: &App) -> Pixels {
    const SEGMENT_PADDING: Pixels = px(12.);
    let theme = cx.theme();
    let widths = titles.iter().map(|title| {
        let run = TextRun {
            len: title.len(),
            font: font(theme.fonts.ui.family.clone()),
            color: theme.colors.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line =
            window
                .text_system()
                .shape_line(title.clone(), theme.metrics.font_size, &[run], None);
        line.width() + theme.metrics.scaled(SEGMENT_PADDING) * 2.
    });
    widths.fold(Pixels::ZERO, |sum, width| sum + width)
}

/// The vaults of the person, and those of each team and of other people below their names.
fn vaults_by_group(menu: ui::Menu, open: &Path, name: &SharedString, cx: &App) -> ui::Menu {
    let groups = cx.try_global::<VaultGroups>();
    let groups = groups.map_or(&[][..], |groups| &groups.0);
    let is_grouped = |path: &Path| {
        let mut here = groups.iter().flat_map(|group| &group.here);
        here.any(|known| known == path)
    };
    let own = AppStore::state(cx).vaults.iter().map(|vault| &vault.path);
    let own = own.filter(|path| *path != open && !is_grouped(path));
    let own: Vec<_> = own.take(MOST_VAULTS).collect();
    let item = |path: &PathBuf| {
        if path == open {
            return Some(MenuItem::new(name.clone(), |_, _| {}).checked(true));
        }
        let name = path.file_name()?.to_string_lossy().into_owned();
        Some(MenuItem::action(
            name,
            Box::new(OpenRecentVault(path.clone())),
        ))
    };
    let open_path = open.to_owned();
    let current = (!is_grouped(open)).then_some(&open_path);
    let menu = current
        .into_iter()
        .chain(own)
        .filter_map(item)
        .fold(menu, ui::Menu::item);
    groups.iter().fold(menu, |menu, group| {
        let menu = menu.heading(group.title.clone());
        let here = group.here.iter().enumerate();
        let here = here.filter(|(place, path)| *place < MOST_VAULTS || *path == open);
        let here = here.filter_map(|(_, path)| item(path));
        let elsewhere = group.elsewhere.iter().take(MOST_VAULTS).map(|vault| {
            let download = Rc::clone(&vault.download);
            MenuItem::new(vault.name.clone(), move |_, cx| download(cx)).icon(IconName::Download)
        });
        here.chain(elsewhere).fold(menu, ui::Menu::item)
    })
}
