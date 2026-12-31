use std::{any::Any, time::Duration};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Context, Div, DragMoveEvent, FontWeight,
    InteractiveElement, IntoElement, IsZero, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, Task, WeakEntity, Window, canvas, div, list, point, px,
    size,
};
use properties::{
    Value,
    database::{GroupKey, RowId},
};
use property_ui::ValueEdit;
use ui::{
    Button, ButtonVariant, ControlSize, IconName, Label, LabelSize, Menu, ThemeContext, Tone,
    rems_from_px,
};
use vault::VaultPath;

use crate::{
    MoveToNextGroup, MoveToPreviousGroup,
    across::Across,
    card::{CardList, CardValues},
    cell::Step,
    group::{group_color, group_id, group_label, group_name},
    open_database::{NewRow, Ready},
    page::{DatabasePage, PAGE_PADDING, page_item},
    row_drag::DraggedRow,
};

const COLUMN_TINT: f32 = 0.18;
const COLUMN_WIDTH: f32 = 264.;
const COLUMN_PADDING: f32 = 8.;
const MOST_VALUES: usize = 3;
/// How near to an edge of the board a card scrolls it.
const EDGE: f32 = 56.;
const MOST_DRIFT: f32 = 16.;
const DRIFT_PAUSE: Duration = Duration::from_millis(16);

/// The groups that show as columns, and where the keyboard is.
#[derive(Default)]
pub(crate) struct Board {
    columns: Vec<Column>,
    across: Across,
    /// The column and the line in it that the keyboard goes to.
    target: (usize, usize),
    /// A card that the keyboard moves to the column of a group. The focus goes with it.
    moved: Option<(VaultPath, String)>,
    /// Scrolls sideways while a card is held at an edge.
    drift: Option<Drift>,
}

struct Drift {
    step: Pixels,
    _run: Task<()>,
}

struct Column {
    /// See [`group_id`].
    id: String,
    group: usize,
    /// Below them is a button for a new one, which has the line after the last card.
    cards: CardList,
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
                },
            };
            column.group = index;
            column.cards.follow(&group.rows);
            column
        });
        self.board.columns = columns.collect();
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
            self.board.target = (column, line);
            self.board.moved = None;
            self.board.across.show_item(column);
            window.focus(&self.entry, cx);
            cx.notify();
        }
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

    /// The new value comes back from the note, and with it the column of the card.
    pub(crate) fn follow_moved_card(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((row, group)) = self.board.moved.take() else {
            return;
        };
        let id = self
            .ready(cx)
            .and_then(|ready| ready.database.id(row.as_str()));
        let mut columns = self.board.columns.iter().enumerate();
        let column = columns.find(|(_, column)| column.id == group);
        let place = column.and_then(|(index, column)| {
            let line = column
                .cards
                .cards
                .iter()
                .position(|card| Some(*card) == id)?;
            Some((index, line))
        });
        match place {
            Some((column, line)) => self.go_to_card(column, line, window, cx),
            None => self.board.moved = Some((row, group)),
        }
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

    fn move_to_column(
        &mut self,
        row: &VaultPath,
        from: usize,
        to: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let group = |index: usize| {
            let column = self.board.columns.get(index)?;
            let group = self.ready(cx)?.evaluation.groups().get(column.group)?;
            Some((group.key.clone(), column.id.clone()))
        };
        if let (Some((from, _)), Some((to, id))) = (group(from), to.and_then(group)) {
            self.board.moved = Some((row.clone(), id));
            self.move_to_group(row, Some(&from), &to, cx);
        }
    }

    pub(crate) fn board_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.board.columns.is_empty() {
            let title = "Board needs a select property";
            let text = "Add a select property such as Status to a note of this folder.";
            return self.missing_property(title, text).into_any_element();
        }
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
            .children(columns);
        across.view(area).into_any_element()
    }

    /// Brings the columns outside of the window to a card that is held at an edge.
    fn drag_card(
        &mut self,
        event: &DragMoveEvent<DraggedRow>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = drift_at(event.event.position, event.bounds);
        if step.is_zero() {
            self.board.drift = None;
        } else if let Some(drift) = &mut self.board.drift {
            drift.step = step;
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
            self.board.drift = Some(Drift { step, _run: run });
        }
    }

    fn drift(&mut self, cx: &mut Context<Self>) -> bool {
        let step = self.board.drift.as_ref().map(|drift| drift.step);
        let step = step.filter(|_| cx.has_active_drag());
        let goes_on = step.is_some_and(|step| self.board.across.scroll_by(step));
        match goes_on {
            true => cx.notify(),
            false => self.board.drift = None,
        }
        goes_on
    }

    fn column(&self, index: usize, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let (ready, column) = (self.ready(cx)?, self.board.columns.get(index)?);
        let group = ready.evaluation.groups().get(column.group)?;
        let count = Label::new(group.rows.len().to_string());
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
                    .child(count.size(LabelSize::Small).tone(Tone::Secondary)),
            );
        let lines =
            cx.processor(move |page: &mut Self, line, _, cx| page.card_line(index, line, cx));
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
        let page = cx.weak_entity();
        let body = canvas(
            move |bounds, window, cx| {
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
                .can_drop(can_drop())
                .on_drop(cx.listener(move |this, dragged: &DraggedRow, _, cx| {
                    this.move_to_group(&dragged.path, dragged.group.as_ref(), &target, cx);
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

    fn card_line(&self, index: usize, line: usize, cx: &Context<Self>) -> AnyElement {
        let card = || {
            let (ready, column) = (self.ready(cx)?, self.board.columns.get(index)?);
            let group = ready.evaluation.groups().get(column.group)?;
            self.card(index, &group.key, *column.cards.cards.get(line)?, ready, cx)
        };
        self.column_line((index, line), cx)
            .pb(rems_from_px(8.))
            .children(card())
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
        let button = Button::new(id, "New")
            .icon(IconName::Plus)
            .variant(ButtonVariant::Ghost)
            .size(ControlSize::Small)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.add_row(new.clone(), window, cx);
            }));
        self.column_line((index, column.cards.cards.len()), cx)
            .pb(rems_from_px(8.))
            .child(button)
            .into_any_element()
    }

    fn card(
        &self,
        column: usize,
        group: &GroupKey,
        row: RowId,
        ready: &Ready,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let path = ready.path(row)?;
        let id = SharedString::from(format!("{}/{path}", group_id(group)));
        let values = CardValues {
            hidden: ready.group_key(),
            most: MOST_VALUES,
        };
        let card = self.note_card(id.clone(), &path, values, ready, cx);
        if !ready.can_change_group() {
            return Some(self.note_place(id, &path, None, card, |menu, _| menu, cx));
        }
        let groups = ready.evaluation.groups().iter();
        let groups = groups.map(|group| (group.key.clone(), group_name(&group.key, ready)));
        let groups: Vec<_> = groups.collect();
        let (row, from) = (path.clone(), group.clone());
        let more = move |menu: Menu, page: &WeakEntity<Self>| {
            let menu = menu.separator().heading("Move To");
            groups.iter().fold(menu, |menu, (group, name)| {
                let is_here = *group == from;
                let (row, from, to) = (row.clone(), from.clone(), group.clone());
                let move_there = page_item(name.clone(), page, move |page, _, cx| {
                    page.move_to_group(&row, Some(&from), &to, cx);
                });
                menu.item(move_there.checked(is_here).disabled(is_here))
            })
        };
        let (back, on) = (path.clone(), path.clone());
        let place = self.note_place(id, &path, Some(Some(group.clone())), card, more, cx);
        let place = place
            .on_action(cx.listener(move |this, _: &MoveToPreviousGroup, _, cx| {
                this.move_to_column(&back, column, column.checked_sub(1), cx);
            }))
            .on_action(cx.listener(move |this, _: &MoveToNextGroup, _, cx| {
                this.move_to_column(&on, column, Some(column + 1), cx);
            }));
        Some(place)
    }

    pub(crate) fn missing_property(
        &self,
        title: &'static str,
        text: &'static str,
    ) -> impl IntoElement + use<> {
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
