use std::{ops::Range, rc::Rc};

use gpui::{
    AnyElement, App, AppContext, Context, Div, ElementId, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, ScrollStrategy, SharedString, StatefulInteractiveElement, Styled,
    UniformListScrollHandle, WeakEntity, Window, div, prelude::FluentBuilder, px, uniform_list,
};
use language::{Text, tr};
use properties::{
    ResolvedProperty,
    database::{GroupKey, RowId, SortDirection, TITLE_KEY, View},
};
use property_ui::{
    DefinitionEditor, ValueCell, ValueRoom, VaultProperties, property_icon, property_name,
};
use ui::{
    Button, ButtonVariant, ContextMenu, Icon, IconName, IconSize, Label, LabelSize, Menu, Popover,
    ThemeContext, Tone, rems_from_px,
};
use vault::VaultPath;
use workspace::NoteSpot;

use crate::{
    MoveRowDown, MoveRowUp,
    across::Across,
    cell::Step,
    group::{group_id, group_label, group_name},
    open_database::{NewRow, Ready},
    page::{DatabasePage, PAGE_PADDING, page_item},
    row_drag::DraggedRow,
    row_templates::template_item,
};

const NAME_WIDTH: f32 = 260.;
const COLUMN_WIDTH: f32 = 150.;
const LINE_HEIGHT: f32 = 38.;
/// What a control has around it in its cell, so that the lines of the table stay in sight.
const CELL_INSET: f32 = 2.;

/// What stands above a column.
struct ColumnName {
    key: String,
    icon: IconName,
    name: SharedString,
    /// Nothing for the names of the notes.
    property: Option<ResolvedProperty>,
}

/// Where the table is scrolled to, and what its lines are.
pub(crate) struct Table {
    lines: Rc<Vec<Line>>,
    down: UniformListScrollHandle,
    across: Across,
    /// The line and the column that the keyboard goes to.
    target: (usize, usize),
    /// The lines in the last frame.
    visible: Range<usize>,
    /// A row that the keyboard moves, and the line that it leaves. The focus goes with it.
    moved: Option<(VaultPath, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Line {
    Group(usize),
    Row { group: usize, row: RowId },
    New(usize),
}

impl Default for Table {
    fn default() -> Self {
        Self {
            lines: Rc::default(),
            down: UniformListScrollHandle::new(),
            across: Across::default(),
            target: (0, 0),
            visible: 0..1,
            moved: None,
        }
    }
}

fn lines(ready: &Ready, is_collapsed: impl Fn(&GroupKey) -> bool) -> Vec<Line> {
    let has_groups = ready.view().group.is_some();
    let mut lines = Vec::with_capacity(ready.evaluation.rows().len() + 1);
    for (index, group) in ready.evaluation.groups().iter().enumerate() {
        if has_groups {
            if group.rows.is_empty() {
                continue;
            }
            lines.push(Line::Group(index));
            if is_collapsed(&group.key) {
                continue;
            }
        }
        let rows = group.rows.iter();
        lines.extend(rows.map(|row| Line::Row {
            group: index,
            row: *row,
        }));
        lines.push(Line::New(index));
    }
    if lines.is_empty() {
        lines.push(Line::New(0));
    }
    lines
}

fn sort_of(view: &View, key: &str) -> Option<SortDirection> {
    let sort = view.sort.iter().next().filter(|sort| sort.key == key)?;
    Some(sort.direction)
}

/// The place of one column: the name takes twice the room of a value.
fn column(index: usize, cx: &App) -> Div {
    let column = div()
        .min_w_0()
        .flex()
        .items_center()
        .h_full()
        .px(rems_from_px(CELL_INSET))
        .border_color(cx.theme().colors.border_subtle)
        .when(index > 0, |column| column.border_l_1());
    match index {
        0 => column
            .min_w(rems_from_px(NAME_WIDTH))
            .flex_basis(rems_from_px(NAME_WIDTH))
            .flex_grow(2.),
        _ => column
            .min_w(rems_from_px(COLUMN_WIDTH))
            .flex_basis(rems_from_px(COLUMN_WIDTH))
            .flex_grow(1.),
    }
}

impl DatabasePage {
    pub(crate) fn lay_out_table(&mut self, cx: &App) {
        let lines = self
            .ready(cx)
            .map(|ready| lines(ready, |group| self.collapsed.contains(&group_id(group))));
        self.table.lines = Rc::new(lines.unwrap_or_default());
    }

    fn column_count(&self, cx: &App) -> usize {
        let ready = self.ready(cx);
        ready.map_or(1, |ready| ready.database.columns(ready.view()).len() + 1)
    }

    /// Gives the focus to a cell. The other lines have only one place for it.
    pub(crate) fn go_to_line(
        &mut self,
        line: usize,
        column: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(kind) = self.table.lines.get(line) else {
            return;
        };
        let columns = match kind {
            Line::Row { .. } => self.column_count(cx),
            Line::Group(_) | Line::New(_) => 1,
        };
        let shown = column.min(columns - 1);
        self.table.target = (line, shown);
        self.table.visible = line..line + 1;
        self.table
            .down
            .scroll_to_item(line, ScrollStrategy::Nearest);
        self.show_column(shown, cx);
        window.focus(&self.entry, cx);
        cx.notify();
    }

    /// Scrolls to a column. While there is something to scroll, every column has its least width.
    fn show_column(&self, column: usize, cx: &App) {
        let across = self.table.across.handle();
        if across.max_offset().x <= px(0.) {
            return;
        }
        let scaled = |size| cx.theme().metrics.scaled(px(size));
        let start = match column {
            0 => px(0.),
            column => scaled(PAGE_PADDING + NAME_WIDTH + COLUMN_WIDTH * (column - 1) as f32),
        };
        let end = match column {
            0 => scaled(NAME_WIDTH),
            _ => start + scaled(COLUMN_WIDTH + PAGE_PADDING),
        };
        let mut offset = across.offset();
        offset.x = offset.x.min(across.bounds().size.width - end).max(-start);
        across.set_offset(offset);
    }

    fn line_of(&self, row: &VaultPath, cx: &App) -> Option<usize> {
        let row = self.ready(cx)?.database.id(row.as_str())?;
        let mut lines = self.table.lines.iter();
        lines.position(|line| matches!(line, Line::Row { row: other, .. } if *other == row))
    }

    /// Scrolls to a row. Says whether the view has it.
    pub(crate) fn show_line_of(&mut self, row: &VaultPath, cx: &App) -> bool {
        let Some(line) = self.line_of(row, cx) else {
            return false;
        };
        self.table.target = (line, 0);
        self.table.visible = line..line + 1;
        self.table
            .down
            .scroll_to_item(line, ScrollStrategy::Nearest);
        true
    }

    pub(crate) fn focus_line_of(
        &mut self,
        row: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.line_of(row, cx).unwrap_or(self.table.target.0);
        self.go_to_line(line, 0, window, cx);
    }

    fn table_cell(&self, line: usize, column: usize, cx: &Context<Self>) -> Div {
        let go = move |page: &mut Self, step, window: &mut Window, cx: &mut Context<Self>| {
            let (line, column) = match step {
                Step::Up => (line.saturating_sub(1), column),
                Step::Down => (line + 1, column),
                Step::Left => (line, column.saturating_sub(1)),
                Step::Right => (line, column + 1),
            };
            page.go_to_line(line, column, window, cx);
        };
        let cell = self.cell(self.table.target == (line, column), go, cx);
        cell.size_full().flex().items_center()
    }

    pub(crate) fn table_view(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let count = self.table.lines.len();
        if !self.table.visible.contains(&self.table.target.0) {
            self.table.target = (self.table.visible.start.min(count.saturating_sub(1)), 0);
        }
        let is_empty = self
            .ready(cx)
            .is_some_and(|ready| ready.evaluation.rows().is_empty());
        let columns = self.column_count(cx);
        let width =
            rems_from_px(NAME_WIDTH + COLUMN_WIDTH * (columns - 1) as f32 + 2. * PAGE_PADDING);
        let lines = uniform_list(
            "lines",
            count,
            cx.processor(|page: &mut Self, range: Range<usize>, _, cx| {
                page.table.visible = range.clone();
                range.map(|line| page.line(line, cx)).collect::<Vec<_>>()
            }),
        );
        let lines = match is_empty {
            true => self.no_rows(cx).into_any_element(),
            false => lines
                .track_scroll(&self.table.down)
                .flex_1()
                .min_h_0()
                .into_any_element(),
        };
        let area = self.table.across.area("table").child(
            div()
                .h_full()
                .min_w(width)
                .flex()
                .flex_col()
                .child(self.column_names(cx))
                .child(lines),
        );
        self.table.across.view(area)
    }

    /// Stands where a database without notes, or without any that fit, has its rows.
    fn no_rows(&mut self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        self.table.target = (0, 0);
        let is_filtered = self
            .ready(cx)
            .is_some_and(|ready| !ready.database.is_empty());
        let (title, text) = match is_filtered {
            true => (
                tr!("No notes to show"),
                tr!("The search or a filter hides the others."),
            ),
            false => (
                tr!("No notes here"),
                tr!("Each note that you add is a row."),
            ),
        };
        let new = Button::new("first-note", tr!("New Note")).on_click(cx.listener(
            |this, _, window, cx| {
                this.add_row(NewRow::default(), window, cx);
            },
        ));
        let title = Label::new(title).size(LabelSize::Large);
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .gap(rems_from_px(6.))
            .pt(rems_from_px(72.))
            .child(title.weight(FontWeight::MEDIUM))
            .child(Label::new(text).tone(Tone::Secondary))
            .child(
                self.table_cell(0, 0, cx)
                    .h_auto()
                    .justify_center()
                    .pt(rems_from_px(10.))
                    .child(new),
            )
    }

    fn column_names(&self, cx: &Context<Self>) -> AnyElement {
        let Some(ready) = self.ready(cx) else {
            return div().into_any_element();
        };
        let types = &ready.database.environment().types;
        let columns = ready.database.columns(ready.view()).into_iter();
        let columns = columns.map(|property| ColumnName {
            key: property.key().to_owned(),
            icon: property_icon(property, types),
            name: property_name(property).to_owned().into(),
            property: Some(property.clone()),
        });
        let title = ColumnName {
            key: TITLE_KEY.to_owned(),
            icon: IconName::Text,
            name: tr!("Name").into(),
            property: None,
        };
        let names = std::iter::once(title).chain(columns);
        let names = names.enumerate().map(|(index, name)| {
            column(index, cx).child(self.column_name(index, name, ready.view(), cx))
        });
        let names: Vec<_> = names.collect();
        div()
            .flex_none()
            .flex()
            .h(rems_from_px(LINE_HEIGHT))
            .mx(rems_from_px(PAGE_PADDING))
            .border_b_1()
            .border_color(cx.theme().colors.border_subtle)
            .children(names)
            .into_any_element()
    }

    fn column_name(
        &self,
        index: usize,
        column: ColumnName,
        view: &View,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let ColumnName {
            key,
            icon,
            name,
            property,
        } = column;
        let direction = sort_of(view, &key);
        let arrow = direction.map(|direction| {
            let icon = match direction {
                SortDirection::Ascending => IconName::ChevronUp,
                SortDirection::Descending => IconName::ChevronDown,
            };
            Icon::new(icon).size(IconSize::XSmall)
        });
        let text = Label::new(name.clone()).tone(match direction {
            Some(_) => Tone::Default,
            None => Tone::Secondary,
        });
        let icon = Icon::new(icon)
            .size(IconSize::Small)
            .color(cx.theme().colors.text_muted);
        let face = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(rems_from_px(6.))
            .child(icon)
            .child(div().min_w_0().truncate().child(text))
            .children(arrow);
        let button = Button::content(("column-name", index), tr!("Menu of {name}"), face);
        let (button, page) = (button.in_cell(), cx.weak_entity());
        let popover = match property.filter(DefinitionEditor::can_edit) {
            Some(property) => {
                let properties = self.rows.read(cx).context().properties.clone();
                let page = page.clone();
                Popover::new(button, move |window, cx| {
                    let (property, properties) = (property.clone(), properties.clone());
                    cx.new(|cx| column_editor(property, direction, properties, &page, window, cx))
                })
                .fills_width()
                .compact()
            }
            None => {
                let (key, page) = (key.clone(), page.clone());
                Popover::menu(button, move |menu, _, _| {
                    column_menu(menu, &key, direction, &page)
                })
            }
        };
        ContextMenu::new(("column", index), move |menu, _, _| {
            column_menu(menu, &key, direction, &page)
        })
        .w_full()
        .min_w_0()
        .child(popover)
    }

    fn line(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let place = div()
            .h(rems_from_px(LINE_HEIGHT))
            .w_full()
            .px(rems_from_px(PAGE_PADDING));
        let Some((ready, line)) = self.ready(cx).zip(self.table.lines.get(index)) else {
            return place.into_any_element();
        };
        match *line {
            Line::Group(group) => {
                let cell = self.table_cell(index, 0, cx);
                place.child(cell.children(self.group_line(group, ready, cx)))
            }
            Line::New(group) => {
                let cell = self.table_cell(index, 0, cx);
                place.child(cell.child(self.new_line(index, group, ready, cx)))
            }
            Line::Row { group, row } => match ready.path(row) {
                Some(path) => place.child(self.row_line(index, group, &path, ready, cx)),
                None => place,
            },
        }
        .into_any_element()
    }

    fn group_line(
        &self,
        group: usize,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let shown = ready.evaluation.groups().get(group)?;
        let id = group_id(&shown.key);
        let is_collapsed = self.collapsed.contains(&id);
        let icon = match is_collapsed {
            true => IconName::ChevronRight,
            false => IconName::ChevronDown,
        };
        let count = Label::new(shown.rows.len().to_string());
        let face = div()
            .flex()
            .items_center()
            .gap(rems_from_px(8.))
            .child(Icon::new(icon).size(IconSize::XSmall))
            .child(group_label(
                &shown.key,
                ready,
                self.rows.read(cx).context(),
                cx,
            ))
            .child(count.size(LabelSize::Small).tone(Tone::Muted));
        let name = group_name(&shown.key, ready);
        let button = Button::content(ElementId::from(("group", group)), name, face)
            .in_cell()
            .discloses(!is_collapsed)
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_group(&id, cx)));
        Some(div().w_full().child(button))
    }

    fn new_line(
        &self,
        line: usize,
        group: usize,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let group = ready.evaluation.groups().get(group);
        let group = group.map(|group| group.key.clone());
        let new = NewRow {
            group,
            ..NewRow::default()
        };
        Button::new(("new", line), tr!("New"))
            .icon(IconName::Plus)
            .variant(ButtonVariant::Ghost)
            .in_cell()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_row(new.clone(), window, cx);
            }))
    }

    fn row_line(
        &self,
        line: usize,
        group: usize,
        path: &VaultPath,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let columns = ready.database.columns(ready.view()).into_iter().cloned();
        let values: Vec<_> = columns
            .enumerate()
            .map(|(index, property)| {
                let index = index + 1;
                let id = SharedString::from(format!("{group}/{path}"));
                let cell = self.value(ElementId::from((id, index)), path, property, cx);
                column(index, cx).child(self.table_cell(line, index, cx).child(cell))
            })
            .collect();
        let (page, row, note) = (cx.weak_entity(), path.clone(), path.clone());
        let theme = cx.theme();
        let can_move = ready.view().sort.is_empty();
        let menu_id = SharedString::from(format!("{group}/{path}"));
        let row = ContextMenu::new(menu_id, move |menu, _, _| row_menu(menu, &row, &page))
            .size_full()
            .flex()
            .child(column(0, cx).child(self.name(line, group, note, can_move, cx)))
            .children(values);
        let fill = match self.is_peeked(path) {
            true => theme.colors.fill_selected,
            false => gpui::transparent_black(),
        };
        self.row_commands(div().size_full(), path, cx)
            .border_b_1()
            .border_color(theme.colors.border_subtle)
            .bg(fill)
            .child(row)
    }

    fn name(
        &self,
        line: usize,
        group: usize,
        path: VaultPath,
        can_move: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(field) = self.name_field(&path) {
            let field = div().w_full().px(rems_from_px(4.)).child(field);
            return field.into_any_element();
        }
        let title = SharedString::from(live_index::title(&path).to_owned());
        let theme = cx.theme();
        let text = div()
            .min_w_0()
            .truncate()
            .font_weight(FontWeight::MEDIUM)
            .text_color(theme.colors.text)
            .child(title.clone());
        let id = SharedString::from(format!("{group}/{path}"));
        let button =
            Button::content(ElementId::from((id.clone(), 0usize)), title.clone(), text).in_cell();
        let opened = path.clone();
        let button = button.on_click(cx.listener(move |this, click, window, cx| {
            this.click_row(&opened, click, window, cx);
        }));
        let place = div()
            .id(SharedString::from(format!("{id}/name")))
            .w_full()
            .min_w_0()
            .child(NoteSpot::row(path.clone(), 0, button));
        let place = match can_move {
            false => place,
            true => self.movable(place, line, path, title, cx),
        };
        self.table_cell(line, 0, cx).child(place).into_any_element()
    }

    /// Lets the mouse and the keyboard put a row in another place.
    fn movable(
        &self,
        place: gpui::Stateful<Div>,
        line: usize,
        path: VaultPath,
        title: SharedString,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let accent = cx.theme().colors.accent;
        let dragged = DraggedRow {
            path: path.clone(),
            title,
            group: None,
        };
        let (up, down) = (path.clone(), path.clone());
        place
            .on_drag(dragged, |row, _, _, cx| cx.new(|_| row.clone()))
            .drag_over::<DraggedRow>(move |style, _, _, _| style.border_t_2().border_color(accent))
            .on_drop(cx.listener(move |this, dragged: &DraggedRow, _, cx| {
                this.move_before(&dragged.path, &path, cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveRowUp, _, cx| {
                if let Some(above) = this.row_at(line.wrapping_sub(1), cx) {
                    this.table.moved = Some((up.clone(), line));
                    this.move_before(&up, &above, cx);
                }
            }))
            .on_action(cx.listener(move |this, _: &MoveRowDown, _, cx| {
                if let Some(below) = this.row_at(line + 1, cx) {
                    this.table.moved = Some((down.clone(), line));
                    this.move_before(&below, &down, cx);
                }
            }))
    }

    /// The new order comes back from the note, and with it the line of the row.
    pub(crate) fn follow_moved_line(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, before)) = self.table.moved.take() else {
            return;
        };
        match self.line_of(&row, cx) {
            Some(line) if line == before => self.table.moved = Some((row, before)),
            Some(line) => self.go_to_line(line, 0, window, cx),
            None => {}
        }
    }

    fn row_at(&self, line: usize, cx: &App) -> Option<VaultPath> {
        match self.table.lines.get(line)? {
            Line::Row { row, .. } => self.ready(cx)?.path(*row),
            Line::Group(_) | Line::New(_) => None,
        }
    }

    fn move_before(&self, dragged: &VaultPath, target: &VaultPath, cx: &App) {
        let change = self.rows.read(cx).move_row(dragged, target, cx);
        self.report(tr!("The row was not moved"), change, cx);
    }

    /// The value of a row, with the control that changes it.
    pub(crate) fn value(
        &self,
        id: ElementId,
        path: &VaultPath,
        property: ResolvedProperty,
        cx: &Context<Self>,
    ) -> ValueCell {
        let context = self.rows.read(cx).context().clone();
        let (rows, page) = (self.rows.downgrade(), cx.weak_entity());
        let current = {
            let (path, property) = (path.clone(), property.clone());
            move |cx: &App| {
                let rows = rows.upgrade()?;
                rows.read(cx).ready()?.value(path.as_str(), &property)
            }
        };
        let (from, opener) = (path.clone(), cx.weak_entity());
        let cell = ValueCell::new(id, property.clone(), context, current).room(ValueRoom::Line);
        let cell = cell.on_open(path.clone(), move |link, window, cx| {
            let from = from.clone();
            let open = |page: &mut Self, cx: &mut Context<Self>| {
                page.in_workspace(window, cx, |workspace, window, cx| {
                    workspace.open_link(from, link, window, cx);
                });
            };
            opener.update(cx, open).ok();
        });
        if !self.rows.read(cx).may_change(path, cx) {
            return cell;
        }
        let path = path.clone();
        cell.on_edit(move |edit, cx| {
            let (path, property) = (path.clone(), property.clone());
            page.update(cx, |page, cx| page.change_value(path, property, edit, cx))
                .ok();
        })
    }
}

/// The menu of a property, with what the table does with its column.
fn column_editor(
    property: ResolvedProperty,
    direction: Option<SortDirection>,
    properties: Entity<VaultProperties>,
    page: &WeakEntity<DatabasePage>,
    window: &mut Window,
    cx: &mut Context<DefinitionEditor>,
) -> DefinitionEditor {
    let key = property.key().to_owned();
    let sort = |wanted: SortDirection| {
        let (page, key) = (page.clone(), key.clone());
        let next = (direction != Some(wanted)).then_some(wanted);
        move |cx: &mut App| {
            let key = key.clone();
            let sort = move |view: &mut View| view.set_sort(&key, next);
            page.update(cx, |page, cx| page.change_view(sort, cx)).ok();
        }
    };
    let (hidden, hiding) = (key.clone(), page.clone());
    let hide = move |cx: &mut App| {
        hiding
            .update(cx, |page, cx| page.toggle_column(&hidden, cx))
            .ok();
    };
    let (ascending, descending) = (SortDirection::Ascending, SortDirection::Descending);
    let is_sorted = |wanted| direction == Some(wanted);
    let copying = page.clone();
    DefinitionEditor::new(property, properties, window, cx)
        .command(
            IconName::ChevronUp,
            tr!("Sort Ascending"),
            is_sorted(ascending),
            sort(ascending),
        )
        .command(
            IconName::ChevronDown,
            tr!("Sort Descending"),
            is_sorted(descending),
            sort(descending),
        )
        .command(IconName::Minus, tr!("Hide Property"), false, hide)
        .on_duplicate(move |copy, cx| {
            let (key, copy) = (key.clone(), copy.to_owned());
            // A view that names its columns would not show the copy.
            let show = move |view: &mut View| {
                if let Some(index) = view.columns.iter().position(|shown| *shown == key) {
                    view.columns.insert(index + 1, copy.clone());
                }
            };
            copying
                .update(cx, |page, cx| page.change_view(show, cx))
                .ok();
        })
}

fn column_menu(
    menu: Menu,
    key: &str,
    direction: Option<SortDirection>,
    page: &WeakEntity<DatabasePage>,
) -> Menu {
    let sort = |label: Text, wanted: Option<SortDirection>| {
        let key = key.to_owned();
        let item = page_item(label, page, move |page, _, cx| {
            let key = key.clone();
            page.change_view(move |view| view.set_sort(&key, wanted), cx);
        });
        item.checked(direction == wanted)
    };
    let menu = menu
        .item(sort(tr!("Sort Ascending"), Some(SortDirection::Ascending)))
        .item(sort(
            tr!("Sort Descending"),
            Some(SortDirection::Descending),
        ))
        .item(sort(tr!("Do Not Sort"), None));
    if key == TITLE_KEY {
        return menu;
    }
    let key = key.to_owned();
    let hide = move |page: &mut DatabasePage, _: &mut Window, cx: &mut Context<DatabasePage>| {
        page.toggle_column(&key, cx);
    };
    menu.separator()
        .item(page_item(tr!("Hide Property"), page, hide))
}

pub(crate) fn row_menu(menu: Menu, row: &VaultPath, page: &WeakEntity<DatabasePage>) -> Menu {
    let [peeked, opened, aside, renamed, trashed] = [(); 5].map(|()| row.clone());
    let peek = page_item(tr!("Open"), page, move |page, window, cx| {
        page.peek(peeked.clone(), window, cx);
    });
    let open = page_item(tr!("Open in Tab"), page, move |page, window, cx| {
        page.open_row(opened.clone(), window, cx);
    });
    let side = page_item(tr!("Open to the Side"), page, move |page, window, cx| {
        page.open_row_aside(aside.clone(), window, cx);
    });
    let rename = page_item(tr!("Rename"), page, move |page, window, cx| {
        page.rename_row(renamed.clone(), window, cx);
    });
    let trash = page_item(tr!("Move to Trash"), page, move |page, window, cx| {
        page.trash_row(trashed.clone(), window, cx);
    });
    menu.item(peek)
        .item(open)
        .item(side)
        .separator()
        .item(rename.icon(IconName::Pencil))
        .item(template_item(row, page))
        .separator()
        .item(trash.icon(IconName::Trash).destructive())
}
