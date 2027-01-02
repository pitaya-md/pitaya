use std::{collections::BTreeSet, fmt::Display};

use gpui::{
    AnyElement, App, AppContext, ClickEvent, Context, Entity, EntityId, EventEmitter, FocusHandle,
    Focusable, FontWeight, InteractiveElement, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Task, WeakEntity, Window, div, px,
};
use language::{Text, tr};
use live_index::LiveIndex;
use markdown_ui::actions::Find;
use properties::{
    ResolvedProperty, ValueEdit,
    database::{View, ViewKind, is_database_note_path},
};
use serde_json::{Value, json};
use ui::{
    Alert, AlertButton, Button, ButtonRole, ButtonVariant, ContextMenu, ControlSize, IconName,
    Label, LabelSize, Menu, MenuItem, Popover, Spinner, TextField, TextFieldEvent, ThemeContext,
    Tone, rems_from_px, show_alert,
};
use vault::VaultPath;
use workspace::{
    Commands, Flushed, Item, ItemEvent, ItemKind, NoteView, OpenItem, OpenVault, OpenVaultEvent,
    Workspace,
};

use crate::{
    SHARE_DATABASE,
    board::Board,
    calendar::Calendar,
    folders::{convert_folder, remove_views},
    gallery::Gallery,
    open_database::{NewRow, OpenDatabase, Ready, is_database},
    peek::Peek,
    table::Table,
};

pub(crate) const PAGE_PADDING: f32 = 34.;

/// A tab with one database.
pub struct DatabasePage {
    pub(crate) rows: Entity<OpenDatabase>,
    pub(crate) workspace: WeakEntity<Workspace>,
    pub(crate) table: Table,
    pub(crate) board: Board,
    pub(crate) calendar: Calendar,
    pub(crate) gallery: Gallery,
    pub(crate) peek: Option<Peek>,
    pub(crate) search: Entity<TextField>,
    pub(crate) shows_filters: bool,
    /// Whether the user opened the field for a search.
    pub(crate) is_searching: bool,
    pub(crate) collapsed: BTreeSet<String>,
    /// The field for the name of a row, while the user changes it.
    pub(crate) renaming: Option<Renaming>,
    /// A new row. The user types its name as soon as it shows.
    pub(crate) created: Option<VaultPath>,
    /// A row under its new name. The focus goes with it to its new place.
    renamed: Option<VaultPath>,
    focus: FocusHandle,
    /// Whether the focus was here in the last frame.
    had_focus: bool,
    /// A place right before the control that gets the focus.
    pub(crate) entry: FocusHandle,
    follow_rows: Subscription,
    _subscriptions: [Subscription; 3],
}

pub(crate) struct Renaming {
    pub row: VaultPath,
    pub field: Entity<TextField>,
    _events: Subscription,
}

pub(crate) fn view_icon(kind: ViewKind) -> IconName {
    match kind {
        ViewKind::Table => IconName::Table,
        ViewKind::Board => IconName::Kanban,
        ViewKind::Calendar => IconName::Calendar,
        ViewKind::Gallery => IconName::Grid,
    }
}

/// Whether a file is the note of a database, as far as the index knows.
pub fn is_database_note(path: &VaultPath, vault: &Entity<OpenVault>, cx: &App) -> bool {
    is_database_note_path(path.as_str())
        && LiveIndex::existing(vault, cx)
            .and_then(|index| index.read(cx).snapshot()?.note(path))
            .is_some_and(|note| is_database(note))
}

/// What a person can do with a view.
#[derive(Clone)]
struct ViewMenu {
    id: String,
    name: SharedString,
    is_default: bool,
    is_only: bool,
    page: WeakEntity<DatabasePage>,
}

impl ViewMenu {
    fn fill(&self, menu: Menu) -> Menu {
        let (id, deleted) = (self.id.clone(), self.id.clone());
        let name = self.name.clone();
        let default = page_item(tr!("Open by Default"), &self.page, move |page, _, cx| {
            page.set_default_view(id.clone(), cx);
        });
        let delete = page_item(
            tr!("Delete View…"),
            &self.page,
            move |page, window, cx| {
                page.delete_view(deleted.clone(), &name, window, cx);
            },
        );
        menu.item(default.checked(self.is_default))
            .separator()
            .item(
                delete
                    .icon(IconName::Trash)
                    .destructive()
                    .disabled(self.is_only),
            )
    }
}

/// How many notes show, and how many there are when some do not.
pub(crate) fn shown_count(ready: &Ready) -> String {
    let (all, shown) = (ready.database.len(), ready.evaluation.rows().len());
    match all == shown {
        true => count(all),
        false => tr!(all, one: "{shown} of {all} note", other: "{shown} of {all} notes"),
    }
}

fn count(count: usize) -> String {
    tr!(count, one: "{count} note", other: "{count} notes")
}

/// An entry of a menu that does something in the page.
pub(crate) fn page_item(
    label: impl Into<SharedString>,
    page: &WeakEntity<DatabasePage>,
    run: impl Fn(&mut DatabasePage, &mut Window, &mut Context<DatabasePage>) + 'static,
) -> MenuItem {
    let page = page.clone();
    MenuItem::new(label, move |window, cx| {
        page.update(cx, |page, cx| run(page, window, cx)).ok();
    })
}

impl DatabasePage {
    pub const ID: &'static str = "database";

    pub(crate) fn kind() -> ItemKind {
        let open = |request, window: &mut Window, cx: &mut App| {
            Task::ready(Ok(cx.new(|cx| Self::new(request, window, cx))))
        };
        ItemKind::new(Self::ID, tr!("Database"), open)
            .icon(IconName::Table)
            .of_folder()
            .claims(is_database_note)
    }

    fn new(request: OpenItem, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let OpenItem {
            location,
            vault,
            workspace,
        } = request;
        let state = &location.state;
        let view = state["viewId"].as_str().map(str::to_owned);
        let collapsed = state["collapsed"].as_array().into_iter().flatten();
        let collapsed = collapsed.filter_map(|group| group.as_str().map(str::to_owned));
        let note = location.path.unwrap_or_else(VaultPath::root);
        let rows = cx.new(|cx| OpenDatabase::new(&vault, note, view, cx));
        let search = Self::search_field(window, cx);
        if let Some(text) = state["search"].as_str() {
            search.update(cx, |search, cx| search.set_text(text, cx));
        }
        let entry = cx.focus_handle().tab_stop(false);
        Self {
            follow_rows: Self::follow_rows(&rows, window, cx),
            _subscriptions: [
                cx.on_focus(&entry, window, |_, window, cx| window.focus_next(cx)),
                cx.on_focus_lost(window, Self::take_focus_back),
                cx.subscribe_in(&vault, window, |this, _, event, window, cx| match event {
                    OpenVaultEvent::Moved { from, to } => {
                        this.follow_move(from, to, window, cx);
                    }
                    OpenVaultEvent::FilesChanged => {
                        this.follow_peeked_file(window, cx);
                        cx.notify();
                    }
                    _ => {}
                }),
            ],
            rows,
            workspace,
            table: Table::default(),
            board: Board::default(),
            calendar: Calendar::default(),
            gallery: Gallery::new(cx),
            peek: None,
            search,
            shows_filters: false,
            is_searching: false,
            collapsed: collapsed.collect(),
            renaming: None,
            created: None,
            renamed: None,
            focus: cx.focus_handle(),
            had_focus: false,
            entry,
        }
    }

    fn follow_rows(
        rows: &Entity<OpenDatabase>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        cx.observe_in(rows, window, |this, _, window, cx| {
            this.rows_changed(window, cx);
        })
    }

    pub(crate) fn rows_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lay_out(cx);
        self.show_properties_in_peek(cx);
        if self.focus.is_focused(window) {
            window.focus(&self.focus_handle(cx), cx);
        }
        self.follow_moved_row(window, cx);
        if let Some(row) = self.created.clone()
            && self.show_row(&row, cx)
        {
            self.created = None;
            self.rename_row(row, window, cx);
        }
        self.follow_renamed_row(window, cx);
        cx.notify();
    }

    /// Only once: a filter or a search can hide the row under its new name.
    fn follow_renamed_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_there = |row: &mut VaultPath| {
            let ready = self.rows.read(cx).ready();
            ready.is_some_and(|ready| ready.database.id(row.as_str()).is_some())
        };
        let Some(row) = self.renamed.take_if(is_there) else {
            return;
        };
        let has_focus = self.focus.contains_focused(window, cx) || window.focused(cx).is_none();
        if self.show_row(&row, cx) && has_focus {
            self.focus_row(&row, window, cx);
        }
    }

    pub(crate) fn view_kind(&self, cx: &App) -> Option<ViewKind> {
        Some(self.ready(cx)?.view().kind)
    }

    fn lay_out(&mut self, cx: &App) {
        match self.view_kind(cx) {
            Some(ViewKind::Board) => self.lay_out_board(cx),
            Some(ViewKind::Calendar) => self.lay_out_calendar(cx),
            _ => self.lay_out_table(cx),
        }
    }

    /// Goes to the first row, such as after a search.
    pub(crate) fn enter_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view_kind(cx) {
            Some(ViewKind::Board) => self.go_to_card(0, 0, window, cx),
            Some(ViewKind::Calendar) => self.enter_calendar(window, cx),
            Some(ViewKind::Gallery) => self.go_to_tile(0, window, cx),
            _ => self.go_to_line(0, 0, window, cx),
        }
    }

    /// Scrolls to a row. Says whether the view has it.
    pub(crate) fn show_row(&mut self, row: &VaultPath, cx: &App) -> bool {
        match self.view_kind(cx) {
            Some(ViewKind::Board) => self.show_card(row, cx),
            Some(ViewKind::Calendar) => self.show_entry(row, cx),
            Some(ViewKind::Gallery) => self.show_tile(row, cx),
            _ => self.show_line_of(row, cx),
        }
    }

    pub(crate) fn focus_row(
        &mut self,
        row: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.view_kind(cx) {
            Some(ViewKind::Board) => self.focus_card(row, window, cx),
            Some(ViewKind::Calendar) => self.focus_entry(row, window, cx),
            Some(ViewKind::Gallery) => self.focus_tile(row, window, cx),
            _ => self.focus_line_of(row, window, cx),
        }
    }

    fn follow_moved_row(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.view_kind(cx) {
            Some(ViewKind::Board) => {}
            Some(ViewKind::Calendar) => self.follow_moved_entry(window, cx),
            _ => self.follow_moved_line(window, cx),
        }
    }

    fn follow_move(
        &mut self,
        from: &VaultPath,
        to: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(peek) = self.peek.as_mut().filter(|peek| peek.row == *from) {
            peek.row = to.clone();
            cx.notify();
        }
        let rows = self.rows.read(cx);
        let rest = rows.note().as_str().strip_prefix(from.as_str());
        let rest = rest.filter(|rest| rest.is_empty() || rest.starts_with('/'));
        if let Some(note) = rest.map(|rest| VaultPath::parse(&format!("{to}{rest}"))) {
            let Ok(note) = note else {
                return;
            };
            let (vault, view) = (rows.vault().clone(), rows.view_id().map(str::to_owned));
            let search = rows.search().to_owned();
            self.rows = cx.new(|cx| OpenDatabase::new(&vault, note, view, cx));
            self.rows
                .update(cx, |rows, cx| rows.set_search(&search, cx));
            self.follow_rows = Self::follow_rows(&self.rows, window, cx);
            cx.emit(ItemEvent::Changed);
            cx.notify();
        }
    }

    /// What had the focus may be gone, such as the cell of a row that another program deleted.
    fn take_focus_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.had_focus) {
            window.focus(&self.focus_handle(cx), cx);
        }
    }

    /// The rows and the view that shows.
    pub fn ready<'a>(&self, cx: &'a App) -> Option<&'a Ready> {
        self.rows.read(cx).ready()
    }

    pub fn database(&self) -> &Entity<OpenDatabase> {
        &self.rows
    }

    /// Tells the user when a change was not made.
    pub(crate) fn report<R: 'static, E: Display + 'static>(
        &self,
        title: Text,
        change: Task<Result<R, E>>,
        cx: &App,
    ) {
        let workspace = self.workspace.clone();
        cx.spawn(async move |cx| {
            if let Err(error) = change.await {
                let report = |workspace: &mut Workspace, cx: &mut Context<Workspace>| {
                    workspace.report(title.as_str(), &error, cx);
                };
                workspace.update(cx, report).ok();
            }
        })
        .detach();
    }

    pub(crate) fn change_view(&self, edit: impl Fn(&mut View) + Send + Sync + 'static, cx: &App) {
        let change = self.rows.read(cx).change_view(edit, cx);
        self.report(tr!("The view was not changed"), change, cx);
    }

    pub(crate) fn change_value(
        &self,
        row: VaultPath,
        property: ResolvedProperty,
        edit: ValueEdit,
        cx: &mut App,
    ) {
        let rows = self.rows.clone();
        let change = rows.update(cx, |rows, cx| rows.change_value(row, property, edit, cx));
        self.report(tr!("The value was not changed"), change, cx);
    }

    /// Shows or hides a property. The settings then name every property that shows.
    pub(crate) fn toggle_column(&self, key: &str, cx: &App) {
        let Some(ready) = self.ready(cx) else {
            return;
        };
        let shown = ready.database.columns(ready.view()).into_iter();
        let mut keys: Vec<_> = shown.map(|property| property.key().to_owned()).collect();
        if let Some(index) = keys.iter().position(|shown| shown == key) {
            keys.remove(index);
        } else {
            let known = ready
                .database
                .properties()
                .iter()
                .map(ResolvedProperty::key);
            let mut later = known.skip_while(|known| *known != key).skip(1);
            let next = later.find_map(|later| keys.iter().position(|shown| shown == later));
            keys.insert(next.unwrap_or(keys.len()), key.to_owned());
        }
        self.change_view(move |view| view.columns.clone_from(&keys), cx);
    }

    /// Moves the note of a row to the trash, where it can be taken back.
    pub(crate) fn trash_row(&self, row: VaultPath, window: &Window, cx: &mut Context<Self>) {
        self.in_workspace(window, cx, |workspace, window, cx| {
            workspace.trash_file(row, window, cx);
        });
    }

    pub fn show_view(&self, view: &str, cx: &mut Context<Self>) {
        self.rows.update(cx, |rows, cx| rows.set_view(view, cx));
        cx.emit(ItemEvent::Moved);
    }

    pub(crate) fn toggle_group(&mut self, group: &str, cx: &mut Context<Self>) {
        if !self.collapsed.remove(group) {
            self.collapsed.insert(group.to_owned());
        }
        self.lay_out(cx);
        cx.emit(ItemEvent::Moved);
        cx.notify();
    }

    /// Runs after this update, because the workspace looks at the page.
    pub(crate) fn in_workspace(
        &self,
        window: &Window,
        cx: &mut App,
        run: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let workspace = self.workspace.clone();
        window.defer(cx, move |window, cx| {
            workspace
                .update(cx, |workspace, cx| run(workspace, window, cx))
                .ok();
        });
    }

    pub(crate) fn open_row(&self, row: VaultPath, window: &Window, cx: &mut App) {
        self.in_workspace(window, cx, |workspace, window, cx| {
            workspace.open_path(row, None, window, cx);
        });
    }

    pub(crate) fn open_row_aside(&self, row: VaultPath, window: &Window, cx: &mut App) {
        self.in_workspace(window, cx, |workspace, window, cx| {
            workspace.open_to_side(row, window, cx);
        });
    }

    /// Shows the note beside the view, or in a tab with the command key.
    pub(crate) fn click_row(
        &mut self,
        row: &VaultPath,
        click: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match click.modifiers().secondary(cx) {
            true => self.open_row(row.clone(), window, cx),
            false => self.peek(row.clone(), window, cx),
        }
    }

    pub(crate) fn add_row(&mut self, new: NewRow, window: &Window, cx: &mut Context<Self>) {
        self.board.motions.awaits_card = self.view_kind(cx) == Some(ViewKind::Board);
        let rows = self.rows.clone();
        let created = rows.update(cx, |rows, cx| rows.add_row(new, cx));
        cx.spawn_in(window, async move |this, cx| {
            let created = created.await;
            this.update_in(cx, |this, window, cx| match created {
                Ok(row) => {
                    this.created = Some(row);
                    this.rows_changed(window, cx);
                }
                Err(error) => {
                    this.board.motions.awaits_card = false;
                    this.report(
                        tr!("The note was not made"),
                        Task::ready(Err::<(), _>(error)),
                        cx,
                    );
                }
            })
            .ok();
        })
        .detach();
    }

    pub(crate) fn rename_row(
        &mut self,
        row: VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.show_row(&row, cx) {
            return;
        }
        let name = live_index::title(&row).to_owned();
        let field = cx.new(|cx| {
            let mut field = TextField::new(tr!("Name"), window, cx);
            field.set_text(&name, cx);
            field.select(0..name.len(), cx);
            field
        });
        let events = cx.subscribe_in(
            &field,
            window,
            |this, field, event, window, cx| match event {
                TextFieldEvent::Changed => {}
                TextFieldEvent::Cancelled => this.stop_renaming(window, cx),
                TextFieldEvent::Submitted | TextFieldEvent::Blurred => {
                    let name = field.read(cx).text(cx);
                    this.finish_renaming(&name, *event == TextFieldEvent::Submitted, window, cx);
                }
            },
        );
        window.focus(&field.focus_handle(cx), cx);
        self.renaming = Some(Renaming {
            row,
            field,
            _events: events,
        });
        cx.notify();
    }

    /// The field for the name of a row, while the user changes it.
    pub(crate) fn name_field(&self, row: &VaultPath) -> Option<Entity<TextField>> {
        let renaming = self.renaming.as_ref()?;
        (renaming.row == *row).then(|| renaming.field.clone())
    }

    pub(crate) fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.focus.contains_focused(window, cx)
    }

    fn stop_renaming(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(renaming) = self.renaming.take() {
            self.focus_row(&renaming.row, window, cx);
        }
    }

    fn finish_renaming(
        &mut self,
        name: &str,
        keeps_focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(Renaming { row: from, .. }) = self.renaming.take() else {
            return;
        };
        cx.notify();
        let has_name = !name.trim().is_empty() && name.trim() != live_index::title(&from);
        let to = has_name.then(|| self.rows.read(cx).renamed_row(name));
        let to = match to.transpose() {
            Ok(to) => to,
            Err(error) => {
                let failed = Task::ready(Err::<(), _>(error));
                return self.report(tr!("The note was not renamed"), failed, cx);
            }
        };
        if keeps_focus {
            self.focus_row(&from, window, cx);
            self.renamed.clone_from(&to);
        }
        if let Some(to) = to {
            let page = cx.weak_entity();
            self.in_workspace(window, cx, move |workspace, window, cx| {
                let moved = workspace.move_file(from, to.clone(), window, cx);
                cx.spawn(async move |_, cx| {
                    if !moved.await {
                        let forget = |page: &mut Self, _: &mut Context<Self>| {
                            page.renamed.take_if(|row| *row == to);
                        };
                        page.update(cx, forget).ok();
                    }
                })
                .detach();
            });
        }
    }

    fn header(&self, ready: &Ready, cx: &Context<Self>) -> impl IntoElement + use<> {
        let notes = count(ready.evaluation.rows().len());
        let new = Button::new("new", tr!("New"))
            .icon(IconName::Plus)
            .joined_right()
            .on_click(cx.listener(|this, _, window, cx| {
                this.add_row(NewRow::default(), window, cx);
            }));
        let title = div()
            .min_w_0()
            .truncate()
            .text_size(rems_from_px(26.))
            .line_height(rems_from_px(32.))
            .font_weight(FontWeight::MEDIUM)
            .child(self.title(cx));
        div()
            .flex()
            .items_center()
            .gap(rems_from_px(10.))
            .px(rems_from_px(PAGE_PADDING))
            .pt(rems_from_px(14.))
            .pb(rems_from_px(14.))
            .child(title)
            .child(
                div()
                    .flex_1()
                    .child(Label::new(notes).tone(Tone::Secondary)),
            )
            .child(self.actions(cx))
            .child(
                div().flex().items_center().gap(px(1.)).child(new).child(
                    div()
                        .debug_selector(|| "database-templates".to_owned())
                        .child(self.templates_menu(ready, cx)),
                ),
            )
    }

    fn actions(&self, cx: &Context<Self>) -> Popover {
        let button =
            Button::icon_only("actions", IconName::MoreHorizontal, tr!("Database Actions"));
        let page = cx.weak_entity();
        let share = Commands::get(SHARE_DATABASE, cx).map(|command| command.action().boxed_clone());
        Popover::menu(button, move |menu, _, _| {
            let share = share.as_ref().map(|action| {
                MenuItem::action(tr!("Share as Template…"), action.boxed_clone())
                    .icon(IconName::User)
            });
            let open = page_item(tr!("Open Settings as Note"), &page, |page, window, cx| {
                let note = page.rows.read(cx).note().clone();
                page.in_workspace(window, cx, |workspace, window, cx| {
                    workspace.open_path(note, Some(0..0), window, cx);
                });
            });
            let remove = page_item(
                tr!("Remove Database Views…"),
                &page,
                |page, window, cx| {
                    let folder = page.rows.read(cx).folder().clone();
                    page.in_workspace(window, cx, |_, window, cx| {
                        remove_views(folder, window, cx);
                    });
                },
            );
            let menu = menu.item(open.icon(IconName::FileText));
            let menu = share.into_iter().fold(menu, ui::Menu::item);
            menu.separator().item(remove.destructive())
        })
    }

    fn views(&self, ready: &Ready, cx: &Context<Self>) -> impl IntoElement + use<> {
        let config = ready.database.config();
        let views = config
            .views
            .iter()
            .map(|view| self.view_tab(view, ready, cx));
        let views: Vec<_> = views.collect();
        div()
            .flex()
            .flex_wrap()
            .max_w_full()
            .items_center()
            .gap(rems_from_px(2.))
            .children(views)
            .child(self.add_view(cx))
    }

    /// The button of a view. The one that shows has its menu beside it, and all have it on a right
    /// click.
    fn view_tab(&self, view: &View, ready: &Ready, cx: &Context<Self>) -> ContextMenu {
        let config = ready.database.config();
        let menu = ViewMenu {
            id: view.id.clone(),
            name: view.name.clone().into(),
            is_default: config.opening_view().is_some_and(|it| it.id == view.id),
            is_only: config.views.len() == 1,
            page: cx.weak_entity(),
        };
        let is_shown = view.id == ready.view().id;
        let id = view.id.clone();
        let show = Button::new(SharedString::from(format!("view-{id}")), view.name.clone())
            .icon(view_icon(view.kind))
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .pressed(is_shown)
            .on_click(cx.listener(move |this, _, _, cx| this.show_view(&id, cx)));
        let options = is_shown.then(|| {
            let label = tr!("Options of {name}", name = view.name);
            let button = Button::icon_only("view-options", IconName::ChevronDown, label)
                .variant(ButtonVariant::Ghost)
                .size(ControlSize::Small)
                .pressed(true)
                .joined_left();
            let menu = menu.clone();
            Popover::menu(button, move |items, _, _| menu.fill(items))
        });
        let show = match is_shown {
            true => show.joined_right(),
            false => show,
        };
        let id = SharedString::from(format!("view-menu-{}", view.id));
        ContextMenu::new(id, move |items, _, _| menu.fill(items))
            .flex()
            .items_center()
            .child(show)
            .children(options)
    }

    fn add_view(&self, cx: &Context<Self>) -> Popover {
        let button = Button::icon_only("add-view", IconName::Plus, tr!("Add View"));
        let page = cx.weak_entity();
        Popover::menu(button.size(ControlSize::Small), move |menu, _, _| {
            ViewKind::ALL.into_iter().fold(menu, |menu, kind| {
                let add = page_item(kind.display_name(), &page, move |page, _, cx| {
                    page.new_view(kind, cx);
                });
                menu.item(add.icon(view_icon(kind)))
            })
        })
    }

    pub fn set_default_view(&self, view: String, cx: &App) {
        let change = self.rows.read(cx).set_default_view(view, cx);
        self.report(tr!("The default view was not changed"), change, cx);
    }

    /// Asks first, because the settings of the view go with it.
    pub fn delete_view(
        &self,
        view: String,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let button = |label: Text, role| AlertButton {
            label: label.into(),
            role,
        };
        let alert = Alert {
            title: tr!("Delete the view “{name}”?").into(),
            message: tr!("Its filters, sorting and order are deleted. The notes stay.").into(),
            buttons: vec![
                button(tr!("Delete View"), ButtonRole::Destructive),
                button(tr!("Cancel"), ButtonRole::Cancel),
            ],
        };
        let answer = show_alert(&alert, window, cx);
        cx.spawn(async move |this, cx| {
            if answer.await != Some(0) {
                return;
            }
            this.update(cx, |this, cx| {
                let change = this.rows.update(cx, |rows, cx| rows.delete_view(view, cx));
                this.report(tr!("The view was not deleted"), change, cx);
                cx.emit(ItemEvent::Moved);
            })
            .ok();
        })
        .detach();
    }

    /// A new board starts with the groups of the view that shows.
    fn new_view(&self, kind: ViewKind, cx: &mut Context<Self>) {
        let Some(ready) = self.ready(cx) else {
            return;
        };
        let id = ready.database.config().clone().add_view(kind);
        let group = ready.view().group.clone();
        let group = group.filter(|_| kind == ViewKind::Board);
        let add = move |config: &mut properties::database::DatabaseConfig| {
            let id = config.add_view(kind);
            if let Some(view) = config.view_mut(&id) {
                view.group.clone_from(&group);
            }
        };
        let change = self.rows.read(cx).change_settings(add, cx);
        self.report(tr!("The view was not added"), change, cx);
        self.show_view(&id, cx);
    }

    fn body(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.view_kind(cx) {
            Some(ViewKind::Board) => self.board_view(window, cx),
            Some(ViewKind::Calendar) => match self.calendar_view(window, cx) {
                Some(calendar) => calendar,
                None => div().into_any_element(),
            },
            Some(ViewKind::Gallery) => self.gallery_view(cx),
            _ => self.table_view(cx).into_any_element(),
        }
    }

    fn empty(&self, cx: &Context<Self>) -> AnyElement {
        let center = div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(rems_from_px(12.));
        if self.rows.read(cx).is_loading() {
            let spinner = Spinner::new("loading", tr!("Reading the database"));
            return center.child(spinner).into_any_element();
        }
        let convert = Button::new("convert", tr!("Turn into Database"))
            .variant(ButtonVariant::Secondary)
            .on_click(cx.listener(|this, _, window, cx| {
                let folder = this.rows.read(cx).folder().clone();
                this.in_workspace(window, cx, |workspace, window, cx| {
                    convert_folder(workspace, folder, window, cx);
                });
            }));
        let text = tr!("Its notes can show as a table. Nothing is moved.");
        center
            .child(Label::new(tr!("This folder is not a database")))
            .child(Label::new(text).tone(Tone::Muted))
            .child(convert)
            .into_any_element()
    }
}

impl EventEmitter<ItemEvent> for DatabasePage {}

impl Focusable for DatabasePage {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match self.view_kind(cx) {
            Some(ViewKind::Board) if !self.has_columns() => self.focus.clone(),
            Some(ViewKind::Calendar) if !self.has_days(cx) => self.focus.clone(),
            Some(ViewKind::Gallery) if !self.has_tiles(cx) => self.focus.clone(),
            Some(_) => self.entry.clone(),
            None => self.focus.clone(),
        }
    }
}

impl Item for DatabasePage {
    fn title(&self, cx: &App) -> SharedString {
        self.rows.read(cx).folder().name().to_owned().into()
    }

    fn state(&self, cx: &App) -> Value {
        json!({
            "viewId": self.rows.read(cx).view_id(),
            "search": self.rows.read(cx).search(),
            "collapsed": self.collapsed,
        })
    }

    fn note_beside(&self, _: &App) -> Option<Entity<NoteView>> {
        self.peeked_note().cloned()
    }

    fn has_problem(&self, cx: &App) -> bool {
        let note = self.peeked_note();
        note.is_some_and(|note| note.read(cx).has_problem(cx))
    }

    fn is_unsaved(&self, cx: &App) -> bool {
        let note = self.peeked_note();
        note.is_some_and(|note| note.read(cx).is_unsaved(cx))
    }

    fn source(&self, cx: &App) -> Option<EntityId> {
        self.peeked_note()?.read(cx).source(cx)
    }

    fn flush(&mut self, cx: &mut Context<Self>) -> Task<Flushed> {
        match self.peeked_note().cloned() {
            Some(note) => note.update(cx, |note, cx| note.flush(cx)),
            None => Task::ready(Flushed::Saved),
        }
    }

    fn abandon(&mut self, cx: &mut Context<Self>) {
        if let Some(note) = self.peeked_note().cloned() {
            note.update(cx, |note, cx| note.abandon(cx));
        }
    }
}

impl Render for DatabasePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.had_focus = self.focus.contains_focused(window, cx);
        self.rows.update(cx, OpenDatabase::follow_day);
        let page = div()
            .debug_selector(|| "database".to_owned())
            .key_context("DatabasePage")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Find, window, cx| this.start_search(window, cx)))
            .on_action(cx.listener(Self::step_out_of_peek))
            .size_full()
            .relative();
        let Some(ready) = self.ready(cx) else {
            return page.child(self.empty(cx));
        };
        let header = self.header(ready, cx).into_any_element();
        let bar = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .items_center()
            .min_h(cx.theme().metrics.control_height)
            .px(rems_from_px(PAGE_PADDING))
            .gap_x(rems_from_px(12.))
            .gap_y(rems_from_px(4.))
            .mb(rems_from_px(8.))
            .child(self.views(ready, cx))
            .child(div().ml_auto().child(self.tools(ready, cx)));
        let filters = self.shows_filters.then(|| self.filter_bar(ready, cx));
        let warning = ready.error.as_ref().map(|error| {
            let text = tr!("The views are not complete: {error}");
            let text = Label::new(text).size(LabelSize::Small).tone(Tone::Error);
            div()
                .px(rems_from_px(PAGE_PADDING))
                .pb(rems_from_px(6.))
                .child(text)
        });
        let body = div().flex_1().min_w_0().child(self.body(window, cx));
        let view = div().flex_1().min_h_0().flex().child(body);
        page.flex()
            .flex_col()
            .child(header)
            .child(bar)
            .children(filters)
            .children(warning)
            .child(view.children(self.peek_view(cx)))
    }
}
