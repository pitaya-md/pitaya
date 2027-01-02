use std::{any::Any, cell::Cell, rc::Rc, time::Duration};

use gpui::{
    Animation, AnimationExt, AnyElement, App, AvailableSpace, Bounds, Context, Div, DragMoveEvent,
    FontWeight, Hsla, InteractiveElement, IntoElement, IsZero, ParentElement, Pixels, Point,
    SharedString, StatefulInteractiveElement, Styled, Task, WeakEntity, Window, canvas, div,
    ease_out_quint, list, point, px, size,
};
use language::{Text, tr};
use properties::{
    Value, ValueEdit,
    database::{GroupKey, RowId},
};
use ui::{
    Button, ButtonVariant, Card, ControlSize, IconName, Label, LabelSize, Menu, ThemeContext, Tone,
    rems_from_px,
};
use vault::VaultPath;

use crate::{
    MoveToNextGroup, MoveToPreviousGroup,
    across::Across,
    card::{CardList, CardValues},
    cell::Step,
    group::{group_color, group_id, group_label, group_name},
    lifted_card::{CARD_GAP, Motions},
    open_database::{NewRow, Ready},
    page::{DatabasePage, PAGE_PADDING, page_item},
    row_drag::DraggedRow,
};

const COLUMN_TINT: f32 = 0.18;
const COLUMN_WIDTH: f32 = 264.;
pub(crate) const COLUMN_PADDING: f32 = 8.;
const MOST_VALUES: usize = 3;
/// How near to an edge of the board a card scrolls it.
const EDGE: f32 = 56.;
const MOST_DRIFT: f32 = 16.;
/// The same for the cards of a column.
const LIST_EDGE: f32 = 32.;
const MOST_LIST_DRIFT: f32 = 9.;
const DRIFT_PAUSE: Duration = Duration::from_millis(16);
const COUNT_TURN: Duration = Duration::from_millis(260);
const ROOM_TINT: f32 = 0.2;

/// The groups that show as columns, and where the keyboard is.
#[derive(Default)]
pub(crate) struct Board {
    pub(crate) columns: Vec<Column>,
    across: Across,
    /// The column and the line in it that the keyboard goes to.
    target: (usize, usize),
    pub(crate) motions: Motions,
    /// Scrolls while a card is held at an edge.
    drift: Option<Drift>,
}

struct Drift {
    /// Sideways, and in the column with this place.
    step: Pixels,
    list_step: Option<(usize, Pixels)>,
    _run: Task<()>,
}

pub(crate) struct Column {
    /// See [`group_id`].
    pub(crate) id: String,
    group: usize,
    /// Below them is a button for a new one, which has the line after the last card.
    pub(crate) cards: CardList,
    /// Where it was drawn.
    pub(crate) bounds: Rc<Cell<Bounds<Pixels>>>,
    counted: Cell<Option<usize>>,
    /// Where the last new count came from, and how many there were.
    turned: Cell<(f32, usize)>,
}

impl Board {
    pub(crate) fn area(&self) -> Bounds<Pixels> {
        self.across.handle().bounds()
    }

    pub(crate) fn show_column(&self, index: usize) {
        self.across.show_item(index);
    }

    pub(crate) fn column_of(&self, group: &GroupKey) -> Option<&Column> {
        let id = group_id(group);
        self.columns.iter().find(|column| column.id == id)
    }

    pub(crate) fn group_of(&self, column: &str, ready: Option<&Ready>) -> Option<GroupKey> {
        let groups = ready?.evaluation.groups().iter();
        let group = groups
            .into_iter()
            .find(|group| group_id(&group.key) == column);
        group.map(|group| group.key.clone())
    }
}

/// What a column shows, from the back to the front.
struct ColumnParts {
    face: AnyElement,
    head: AnyElement,
    list: AnyElement,
    foot: AnyElement,
}

impl ColumnParts {
    /// The cards get the room that the head and the foot leave, and scroll in it. The foot and the
    /// face then end where the cards do, so they are laid out after the list knows its cards.
    fn lay_out(
        mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
        filled: impl FnOnce(Bounds<Pixels>, &App) -> Option<Pixels>,
    ) -> Self {
        let width = bounds.size.width;
        let line = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
        let head = self.head.layout_as_root(line, window, cx).height;
        let foot = self.foot.layout_as_root(line, window, cx).height;
        let room = Bounds::new(
            bounds.origin + point(px(0.), head),
            size(width, (bounds.size.height - head - foot).max(px(0.))),
        );
        self.head.prepaint_at(bounds.origin, window, cx);
        let space = room.size.map(AvailableSpace::Definite);
        self.list.prepaint_as_root(room.origin, space, window, cx);
        let end = head + filled(room, cx).unwrap_or(room.size.height);
        let below = bounds.origin + point(px(0.), end);
        self.foot.prepaint_at(below, window, cx);
        let face = size(width, end + foot).map(AvailableSpace::Definite);
        self.face.prepaint_as_root(bounds.origin, face, window, cx);
        self
    }

    fn paint(mut self, window: &mut Window, cx: &mut App) {
        let parts = [
            &mut self.face,
            &mut self.head,
            &mut self.list,
            &mut self.foot,
        ];
        for part in parts {
            part.paint(window, cx);
        }
    }
}

fn room_color(group: &GroupKey, cx: &App) -> Hsla {
    let quiet = cx.theme().colors.fill_quiet_strong;
    group_color(group, cx).map_or(quiet, |color| color.opacity(ROOM_TINT))
}

fn is_from(dragged: &dyn Any, group: &GroupKey) -> bool {
    let dragged = dragged.downcast_ref::<DraggedRow>();
    dragged.is_some_and(|dragged| dragged.group.as_ref() == Some(group))
}

/// How far each step goes with a card held here, faster nearer to the edge.
fn drift_at(position: Point<Pixels>, area: Bounds<Pixels>) -> Pixels {
    if !area.contains(&position) {
        return px(0.);
    }
    let edge = px(EDGE).min(area.size.width / 4.);
    let before = (area.left() + edge - position.x).max(px(0.));
    let after = (position.x - area.right() + edge).max(px(0.));
    px(MOST_DRIFT) * ((before - after) / edge)
}

impl DatabasePage {
    pub(crate) fn lay_out_board(&mut self, cx: &App) {
        let mut before = std::mem::take(&mut self.board.columns);
        let Some(ready) = self.ready(cx).filter(|ready| ready.group_key().is_some()) else {
            return;
        };
        let mut born = None;
        let groups = ready.evaluation.groups().iter().enumerate();
        let shown = groups.filter(|(_, group)| match group.key {
            GroupKey::NoValue => !group.rows.is_empty(),
            _ => true,
        });
        let columns = shown.map(|(index, group)| {
            let id = group_id(&group.key);
            let known = before.iter().position(|column| column.id == id);
            let mut column = match known {
                Some(known) => before.swap_remove(known),
                None => Column {
                    id,
                    group: 0,
                    cards: CardList::new(),
                    bounds: Rc::default(),
                    counted: Cell::default(),
                    turned: Cell::default(),
                },
            };
            column.group = index;
            let out = |row: &RowId| {
                let row = ready.database.row(*row);
                row.is_some_and(|row| self.board.motions.is_out(&row.path, &column.id))
            };
            let cards: Vec<_> = group.rows.iter().copied().filter(|row| !out(row)).collect();
            if self.board.motions.awaits_card && known.is_some() {
                let new = cards.iter().find(|card| !column.cards.cards.contains(card));
                born = born.take().or_else(|| ready.path(*new?));
            }
            column.cards.follow(&cards);
            column
        });
        let columns = columns.collect();
        self.board.columns = columns;
        if let Some(row) = born {
            self.board.motions.welcome(row);
        }
    }

    pub(crate) fn has_columns(&self) -> bool {
        !self.board.columns.is_empty()
    }

    /// Gives the focus to a card, or to the button below the last one.
    pub(crate) fn go_to_card(
        &mut self,
        column: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(shown) = self.board.columns.get(column) {
            let line = line.min(shown.cards.cards.len());
            shown.cards.show(line);
            self.board.across.show_item(column);
            self.focus_line(column, line, window, cx);
        }
    }

    /// Gives the focus to a card that is in sight already.
    pub(crate) fn focus_line(
        &mut self,
        column: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.board.target = (column, line);
        window.focus(&self.entry, cx);
        cx.notify();
    }

    fn step_from_card(
        &mut self,
        (column, line): (usize, usize),
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (column, line) = match step {
            Step::Up => (column, line.saturating_sub(1)),
            Step::Down => (column, line + 1),
            Step::Left => (column.saturating_sub(1), line),
            Step::Right => (column + 1, line),
        };
        self.go_to_card(column, line, window, cx);
    }

    pub(crate) fn place_of_card(&self, row: &VaultPath, cx: &App) -> Option<(usize, usize)> {
        let row = self.ready(cx)?.database.id(row.as_str())?;
        let mut columns = self.board.columns.iter().enumerate();
        columns.find_map(|(index, column)| {
            let line = column.cards.cards.iter().position(|card| *card == row)?;
            Some((index, line))
        })
    }

    /// Scrolls to a card. Says whether the view has it.
    pub(crate) fn show_card(&mut self, row: &VaultPath, cx: &App) -> bool {
        let place = self.place_of_card(row, cx);
        if let Some((column, line)) = place {
            self.board.columns[column].cards.show(line);
            self.board.across.show_item(column);
            self.board.target = (column, line);
        }
        place.is_some()
    }

    pub(crate) fn focus_card(
        &mut self,
        row: &VaultPath,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (column, line) = self.place_of_card(row, cx).unwrap_or(self.board.target);
        self.go_to_card(column, line, window, cx);
    }

    /// Changes the value that the board is grouped by. The other values of a list stay.
    pub(crate) fn move_to_group(
        &self,
        row: &VaultPath,
        from: Option<&GroupKey>,
        to: &GroupKey,
        cx: &mut App,
    ) {
        let edit = self.ready(cx).and_then(|ready| {
            let property = ready.database.property(ready.group_key()?)?;
            let id = ready.database.id(row.as_str())?;
            let value = ready.database.moved_value(id, property, from, to);
            Some((property.clone(), value.unwrap_or(Value::Null)))
        });
        if let Some((property, value)) = edit {
            self.change_value(row.clone(), property, ValueEdit::Set(value), cx);
        }
    }

    pub(crate) fn step_to_column(
        &mut self,
        row: &VaultPath,
        from: &str,
        step: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let columns = &self.board.columns;
        let to = columns.iter().position(|column| column.id == from);
        let to = to.and_then(|index| columns.get(index.checked_add_signed(step)?));
        let group = |id: &str| self.board.group_of(id, self.ready(cx));
        if let (Some(from), Some(to)) = (group(from), to.and_then(|to| group(&to.id))) {
            self.send_card(row, &from, &to, window, cx);
        }
    }

    pub(crate) fn board_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.board.columns.is_empty() {
            let title = tr!("Board needs a select property");
            let text = tr!("Add a select property such as Status to a note of this folder.");
            return self.missing_property(title, text).into_any_element();
        }
        self.move_cards(window, cx);
        let (column, line) = self.board.target;
        let column = column.min(self.board.columns.len() - 1);
        let shown = &self.board.columns[column];
        let line = shown.cards.in_sight(line.min(shown.cards.cards.len()));
        self.board.target = (column, line);
        let columns = (0..self.board.columns.len()).filter_map(|index| self.column(index, cx));
        let columns: Vec<_> = columns.collect();
        let across = &self.board.across;
        let area = across
            .area("board")
            .flex()
            .gap(rems_from_px(12.))
            .px(rems_from_px(PAGE_PADDING))
            .pt(rems_from_px(4.))
            .pb(rems_from_px(16.))
            .on_drag_move(cx.listener(Self::drag_card))
            .on_drop(cx.listener(|this, dragged: &DraggedRow, window, cx| {
                this.drop_card(dragged.group.as_ref(), window, cx);
            }))
            .children(columns);
        let view = across.view(area).children(self.lifted_view(cx));
        view.into_any_element()
    }

    /// Brings the columns outside of the window to a card that is held at an edge.
    fn drag_card(
        &mut self,
        event: &DragMoveEvent<DraggedRow>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = event.event.position;
        self.aim_card(position, cx);
        let step = drift_at(position, event.bounds);
        let list_step = self.list_drift_at(position);
        if step.is_zero() && list_step.is_none() {
            self.board.drift = None;
        } else if let Some(drift) = &mut self.board.drift {
            drift.step = step;
            drift.list_step = list_step;
        } else {
            let run = cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(DRIFT_PAUSE).await;
                    let goes_on = this.update(cx, |this, cx| this.drift(cx));
                    if !goes_on.unwrap_or(false) {
                        return;
                    }
                }
            });
            self.board.drift = Some(Drift {
                step,
                list_step,
                _run: run,
            });
        }
    }

    fn list_drift_at(&self, position: Point<Pixels>) -> Option<(usize, Pixels)> {
        let mut columns = self.board.columns.iter();
        let index = columns.position(|column| column.bounds.get().contains(&position))?;
        let list = &self.board.columns[index].cards.list;
        let (view, edge) = (list.viewport_bounds(), px(LIST_EDGE));
        let before = (view.top() + edge - position.y).clamp(px(0.), edge);
        let after = (position.y - view.bottom() + edge).clamp(px(0.), edge);
        let step = px(MOST_LIST_DRIFT) * ((after - before) / edge);
        let can_scroll = list.max_offset_for_scrollbar().y > px(0.);
        (can_scroll && !step.is_zero()).then_some((index, step))
    }

    fn drift(&mut self, cx: &mut Context<Self>) -> bool {
        let drift = self.board.drift.as_ref().filter(|_| cx.has_active_drag());
        let Some((step, list_step)) = drift.map(|drift| (drift.step, drift.list_step)) else {
            self.board.drift = None;
            return false;
        };
        let went_across = !step.is_zero() && self.board.across.scroll_by(step);
        let went_along = list_step.is_some_and(|(index, step)| {
            let list = self
                .board
                .columns
                .get(index)
                .map(|column| &column.cards.list);
            list.is_some_and(|list| {
                let before = list.scroll_px_offset_for_scrollbar();
                list.scroll_by(step);
                list.scroll_px_offset_for_scrollbar() != before
            })
        });
        let goes_on = went_across || went_along;
        match goes_on {
            true => self.aim_again(cx),
            false => self.board.drift = None,
        }
        goes_on
    }

    fn column(&self, index: usize, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (ready, column) = (self.ready(cx)?, self.board.columns.get(index)?);
        let group = ready.evaluation.groups().get(column.group)?;
        let context = self.rows.read(cx).context();
        let theme = cx.theme();
        let color = group_color(&group.key, cx);
        let name = match color {
            Some(_) => Label::new(group_name(&group.key, ready))
                .weight(FontWeight::MEDIUM)
                .into_any_element(),
            None => group_label(&group.key, ready, context, cx),
        };
        let head = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(rems_from_px(8.))
            .h(rems_from_px(38.))
            .pt(rems_from_px(2.))
            .px(rems_from_px(COLUMN_PADDING + 6.))
            .child(div().min_w_0().child(name))
            .child(
                div()
                    .flex_none()
                    .child(self.count(column, group.rows.len())),
            );
        let lines = cx.processor(move |page: &mut Self, line, window, cx| {
            page.card_line(index, line, window, cx)
        });
        let ground = color.map_or(theme.colors.fill_quiet, |color| color.opacity(COLUMN_TINT));
        let marked = color.unwrap_or(theme.colors.accent);
        let target = group.key.clone();
        let is_open = ready.can_change_group();
        let can_drop = || {
            let here = group.key.clone();
            move |dragged: &dyn Any, _: &mut Window, _: &mut App| {
                is_open && !is_from(dragged, &here)
            }
        };
        let place = SharedString::from(format!("column-{}", column.id));
        let face = div()
            .size_full()
            .rounded(rems_from_px(14.))
            .border_2()
            .border_color(gpui::transparent_black())
            .bg(ground)
            .can_drop(can_drop())
            // Without a style of its own it does not follow the drag over its group.
            .drag_over::<DraggedRow>(move |style, _, _, _| style.border_color(marked))
            .group_drag_over::<DraggedRow>(place.clone(), move |style| style.border_color(marked));
        let parts = ColumnParts {
            face: face.into_any_element(),
            head: head.into_any_element(),
            list: list(column.cards.list.clone(), lines)
                .size_full()
                .into_any_element(),
            foot: self.new_card(index, column, &group.key, cx),
        };
        let place_of_column = column.bounds.clone();
        let page = cx.weak_entity();
        let body = canvas(
            move |bounds, window, cx| {
                place_of_column.set(bounds);
                parts.lay_out(bounds, window, cx, |room, cx| {
                    let page = page.upgrade()?;
                    let column = page.read(cx).board.columns.get(index)?;
                    Some(column.cards.height_in(room))
                })
            },
            |_, parts, window, cx| parts.paint(window, cx),
        );
        Some(
            div()
                .id(place.clone())
                .group(place)
                .aria_label(group_name(&group.key, ready))
                .flex_none()
                .w(rems_from_px(COLUMN_WIDTH))
                .h_full()
                .can_drop(move |_, _, _| is_open)
                .on_drop(cx.listener(move |this, dragged: &DraggedRow, window, cx| {
                    let group = dragged.group.as_ref();
                    match this.board.motions.is_held() {
                        true => this.drop_card(group, window, cx),
                        false if group == Some(&target) => {}
                        false => this.move_to_group(&dragged.path, group, &target, cx),
                    }
                }))
                .child(body.size_full()),
        )
    }

    /// A place of the keyboard in a column.
    fn column_line(&self, place: (usize, usize), cx: &Context<Self>) -> Div {
        let go = move |page: &mut Self, step, window: &mut Window, cx: &mut Context<Self>| {
            page.step_from_card(place, step, window, cx);
        };
        self.cell(self.board.target == place, go, cx)
            .flex()
            .w_full()
            .px(rems_from_px(COLUMN_PADDING))
    }

    fn card_line(
        &self,
        index: usize,
        line: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let card = |cx: &Context<Self>| {
            let (ready, column) = (self.ready(cx)?, self.board.columns.get(index)?);
            let group = ready.evaluation.groups().get(column.group)?;
            let row = *column.cards.cards.get(line)?;
            let room = self.room_view(&column.id, line, room_color(&group.key, cx), cx);
            let card = self.card(&column.id, &group.key, row, ready, cx)?;
            let card = self
                .column_line((index, line), cx)
                .pb(px(CARD_GAP))
                .child(card);
            Some((room, card, ready.path(row)))
        };
        let Some((room, shown, row)) = card(cx) else {
            return div().into_any_element();
        };
        let share = row.and_then(|row| self.board.motions.is_born(&row));
        let Some(share) = share else {
            return div()
                .w_full()
                .children(room)
                .child(shown)
                .into_any_element();
        };
        let width = self.board.columns[index].bounds.get().size.width;
        let space = size(AvailableSpace::Definite(width), AvailableSpace::MinContent);
        let height = shown
            .into_any_element()
            .layout_as_root(space, window, cx)
            .height;
        let grown = card(cx).map(|(_, card, _)| card);
        div()
            .w_full()
            .h(height * share)
            .overflow_hidden()
            .opacity(share.min(1.))
            .children(grown)
            .into_any_element()
    }

    /// How many notes a column has. A new number comes from the side that it counts to.
    fn count(&self, column: &Column, count: usize) -> AnyElement {
        let before = column.counted.replace(Some(count));
        let (from, id) = match before {
            Some(before) if before != count => {
                let from = if count > before { 9. } else { -9. };
                column.turned.set((from, column.turned.get().1 + 1));
                column.turned.get()
            }
            _ => column.turned.get(),
        };
        let label = Label::new(count.to_string())
            .size(LabelSize::Small)
            .tone(Tone::Secondary);
        let label = div().relative().child(label);
        if id == 0 {
            return label.into_any_element();
        }
        let turn = Animation::new(COUNT_TURN).with_easing(ease_out_quint());
        let id = SharedString::from(format!("count-{}-{id}", column.id));
        label
            .with_animation(id, turn, move |label, share| {
                label.top(px(from * (1. - share))).opacity(share)
            })
            .into_any_element()
    }

    fn new_card(
        &self,
        index: usize,
        column: &Column,
        group: &GroupKey,
        cx: &Context<Self>,
    ) -> AnyElement {
        let new = NewRow {
            group: Some(group.clone()),
            ..NewRow::default()
        };
        let id = SharedString::from(format!("new-{}", column.id));
        let button = Button::new(id, tr!("New"))
            .icon(IconName::Plus)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_row(new.clone(), window, cx);
            }));
        let line = column.cards.cards.len();
        let button = self
            .column_line((index, line), cx)
            .pb(rems_from_px(8.))
            .child(button);
        div()
            .w_full()
            .children(self.room_view(&column.id, line, room_color(group, cx), cx))
            .child(button)
            .into_any_element()
    }

    pub(crate) fn board_card(
        &self,
        id: SharedString,
        path: &VaultPath,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Card {
        let values = CardValues {
            hidden: ready.group_key(),
            most: MOST_VALUES,
        };
        self.note_card(id, path, values, ready, cx)
    }

    fn card(
        &self,
        column: &str,
        group: &GroupKey,
        row: RowId,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let path = ready.path(row)?;
        let id = SharedString::from(format!("{}/{path}", group_id(group)));
        let card = self.board_card(id.clone(), &path, ready, cx);
        if !ready.can_change_group() {
            return Some(self.note_place(id, &path, None, card, |menu, _| menu, cx));
        }
        let groups = ready.evaluation.groups().iter();
        let groups = groups.map(|group| (group.key.clone(), group_name(&group.key, ready)));
        let groups: Vec<_> = groups.collect();
        let (row, from) = (path.clone(), group.clone());
        let more = move |menu: Menu, page: &WeakEntity<Self>| {
            let menu = menu.separator().heading(tr!("Move To"));
            groups.iter().fold(menu, |menu, (group, name)| {
                let is_here = *group == from;
                let (row, from, to) = (row.clone(), from.clone(), group.clone());
                let move_there = page_item(name.clone(), page, move |page, window, cx| {
                    page.send_card(&row, &from, &to, window, cx);
                });
                menu.item(move_there.checked(is_here).disabled(is_here))
            })
        };
        let (back, on) = (path.clone(), path.clone());
        let (left, right) = (column.to_owned(), column.to_owned());
        let place = self.note_place(id, &path, Some(Some(group.clone())), card, more, cx);
        let place = place
            .debug_selector(|| format!("card-{path}"))
            .on_action(
                cx.listener(move |this, _: &MoveToPreviousGroup, window, cx| {
                    this.step_to_column(&back, &left, -1, window, cx);
                }),
            )
            .on_action(cx.listener(move |this, _: &MoveToNextGroup, window, cx| {
                this.step_to_column(&on, &right, 1, window, cx);
            }));
        Some(place)
    }

    pub(crate) fn missing_property(&self, title: Text, text: Text) -> impl IntoElement + use<> {
        div()
            .debug_selector(|| "missing-property".to_owned())
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(rems_from_px(6.))
            .child(Label::new(title))
            .child(Label::new(text).tone(Tone::Muted))
    }
}
