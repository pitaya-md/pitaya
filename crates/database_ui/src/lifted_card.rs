use std::{
    cell::Cell,
    time::{Duration, Instant},
};

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, Context, Div, Entity, FocusHandle, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, Size, SpringConfig, StatefulInteractiveElement, Styled,
    WeakEntity, Window, canvas, div, point, px,
};
use properties::database::{GroupKey, RowId};
use ui::{Spring, ThemeContext, ThemeFont, rems_from_px, spring};
use vault::VaultPath;

use crate::{
    MoveToNextGroup, MoveToPreviousGroup, board::COLUMN_PADDING, cell::CELL_CONTEXT,
    open_database::Ready, page::DatabasePage, row_drag::DraggedRow,
};

/// Below each card.
pub(crate) const CARD_GAP: f32 = 8.;
const MOVE: SpringConfig = spring(0.34, 0.12);
const GROW: SpringConfig = spring(0.38, 0.24);
/// How much of the speed of the mouse a card keeps.
const THROW: f32 = 0.4;
const MOST_SPEED: f32 = 900.;
/// A mouse that rests this long has no speed any more.
const REST: Duration = Duration::from_millis(60);
/// A change that did not come back from the note after this is not waited for.
const MOST_WAIT: Duration = Duration::from_millis(1500);

/// A place between the cards of a column, without the card that is lifted.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Spot {
    /// See [`crate::group::group_id`].
    pub column: String,
    pub line: usize,
}

/// A card off its column, under the mouse or on its way to a place.
pub(crate) struct Lifted {
    pub row: VaultPath,
    from: Spot,
    /// Where the room for it is.
    to: Spot,
    size: Size<Pixels>,
    /// Where on the card the mouse holds it.
    grip: Point<Pixels>,
    trail: Trail,
    flight: Option<Flight>,
    /// Keeps the keyboard with the card.
    focus: FocusHandle,
}

/// Where the mouse was last, and how fast it went.
struct Trail {
    position: Point<Pixels>,
    speed: Point<f32>,
    at: Instant,
}

struct Flight {
    left: Spring,
    top: Spring,
    since: Instant,
}

/// The room between two cards, which opens for a lifted one and closes after it.
struct Room {
    spot: Spot,
    height: Spring,
}

/// A new card, which the column grows for.
struct Born {
    row: VaultPath,
    share: Spring,
}

/// What moves on a board.
#[derive(Default)]
pub(crate) struct Motions {
    lifted: Option<Lifted>,
    rooms: Vec<Room>,
    /// Whether the next new card comes from this page.
    pub awaits_card: bool,
    born: Option<Born>,
    last_frame: Option<Instant>,
    /// Where the room of the lifted card was drawn.
    place: std::rc::Rc<Cell<Option<Point<Pixels>>>>,
}

impl Trail {
    fn follow(&mut self, position: Point<Pixels>, now: Instant) {
        let seconds = now.duration_since(self.at).as_secs_f32();
        if seconds > 0. {
            let step = position - self.position;
            let speed = |before: f32, step: Pixels| before * 0.5 + step.as_f32() / seconds * 0.5;
            self.speed = point(speed(self.speed.x, step.x), speed(self.speed.y, step.y));
            self.at = now;
        }
        self.position = position;
    }

    fn throw(&self, now: Instant) -> Point<f32> {
        match now.duration_since(self.at) > REST {
            true => Point::default(),
            false => self
                .speed
                .map(|speed| (speed * THROW).clamp(-MOST_SPEED, MOST_SPEED)),
        }
    }
}

impl Flight {
    fn new(from: Point<Pixels>, speed: Point<f32>, since: Instant) -> Self {
        Self {
            left: Spring::at(from.x.as_f32(), MOVE).with_velocity(speed.x),
            top: Spring::at(from.y.as_f32(), MOVE).with_velocity(speed.y),
            since,
        }
    }

    fn position(&self) -> Point<Pixels> {
        point(px(self.left.value()), px(self.top.value()))
    }
}

impl Motions {
    /// Whether the mouse holds a card.
    pub fn is_held(&self) -> bool {
        self.lifted
            .as_ref()
            .is_some_and(|lifted| lifted.flight.is_none())
    }

    /// The card that a column leaves out, because it is drawn somewhere else.
    pub fn is_out(&self, row: &str, column: &str) -> bool {
        self.lifted.as_ref().is_some_and(|lifted| {
            lifted.row.as_str() == row
                && (lifted.from.column == column || lifted.to.column == column)
        })
    }

    pub fn room(&self, column: &str, line: usize) -> Pixels {
        let here = |room: &&Room| room.spot.line == line && room.spot.column == column;
        let room = self.rooms.iter().find(here);
        room.map_or(px(0.), |room| px(room.height.value()).max(px(0.)))
    }

    fn open_room(&mut self, spot: &Spot, height: Pixels) {
        for room in &mut self.rooms {
            room.height.go_to(0.);
        }
        match self.rooms.iter_mut().find(|room| room.spot == *spot) {
            Some(room) => room.height.go_to(height.as_f32()),
            None => {
                let mut room = Room {
                    spot: spot.clone(),
                    height: Spring::at(0., MOVE),
                };
                room.height.go_to(height.as_f32());
                self.rooms.push(room);
            }
        }
    }

    pub fn is_born(&self, row: &VaultPath) -> Option<f32> {
        let born = self.born.as_ref()?;
        (born.row == *row).then(|| born.share.value().max(0.))
    }

    pub fn welcome(&mut self, row: VaultPath) {
        let mut share = Spring::at(0., GROW);
        share.go_to(1.);
        self.awaits_card = false;
        self.born = Some(Born { row, share });
    }

    fn advance(&mut self, now: Instant, cx: &App) {
        let last = self.last_frame.replace(now).unwrap_or(now);
        let elapsed = now.duration_since(last);
        for room in &mut self.rooms {
            room.height.advance(elapsed, cx);
        }
        self.rooms
            .retain(|room| room.height.target() > 0. || !room.height.is_still());
        if let Some(born) = &mut self.born {
            born.share.advance(elapsed, cx);
        }
        self.born.take_if(|born| born.share.is_still());
        if let Some(flight) = self.lifted.as_mut().and_then(|it| it.flight.as_mut()) {
            if let Some(place) = self.place.get() {
                flight.left.go_to(place.x.as_f32());
                flight.top.go_to(place.y.as_f32());
            }
            flight.left.advance(elapsed, cx);
            flight.top.advance(elapsed, cx);
        }
    }

    fn is_moving(&self) -> bool {
        self.born.is_some()
            || self.rooms.iter().any(|room| !room.height.is_still())
            || self
                .lifted
                .as_ref()
                .is_some_and(|lifted| lifted.flight.is_some())
    }
}

/// The line that a card gets by the order of the view, among the others of a column.
fn line_by_order(row: RowId, cards: &[RowId], ready: &Ready) -> usize {
    let rows = ready.evaluation.rows().iter();
    let mut before = rows.take_while(|other| **other != row).peekable();
    let mut line = 0;
    for card in cards {
        // Both have the order of the view.
        if !before.any(|other| other == card) {
            break;
        }
        line += 1;
    }
    line
}

impl DatabasePage {
    /// Takes a card off its column and leaves its room open.
    fn lift_card(
        &mut self,
        row: &VaultPath,
        group: &GroupKey,
        grip: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        let (from, size) = match &self.board.motions.lifted {
            Some(lifted) if lifted.row == *row => {
                (self.has_arrived(cx)).then(|| (lifted.to.clone(), lifted.size))?
            }
            _ => {
                self.put_down(window, cx);
                self.spot_of(row, group, window, cx)?
            }
        };
        let position = window.mouse_position();
        let now = cx.background_executor().now();
        let motions = &mut self.board.motions;
        motions.rooms.clear();
        motions.rooms.push(Room {
            spot: from.clone(),
            height: Spring::at((size.height + px(CARD_GAP)).as_f32(), MOVE),
        });
        motions.place.set(None);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        motions.lifted = Some(Lifted {
            row: row.clone(),
            to: from.clone(),
            from,
            size,
            grip,
            trail: Trail {
                position,
                speed: Point::default(),
                at: now,
            },
            flight: None,
            focus,
        });
        self.lay_out_board(cx);
        cx.notify();
        Some(())
    }

    fn spot_of(
        &self,
        row: &VaultPath,
        group: &GroupKey,
        window: &Window,
        cx: &App,
    ) -> Option<(Spot, Size<Pixels>)> {
        let id = self.ready(cx)?.database.id(row.as_str())?;
        let column = self.board.column_of(group)?;
        let line = column.cards.cards.iter().position(|card| *card == id)?;
        let mut size = column.cards.list.bounds_for_item(line)?.size;
        let pixels = |length: f32| rems_from_px(length).to_pixels(window.rem_size());
        size.width -= pixels(COLUMN_PADDING) * 2.;
        size.height -= px(CARD_GAP) + self.board.motions.room(&column.id, line);
        let column = column.id.clone();
        Some((Spot { column, line }, size))
    }

    /// Opens the room where the card goes if the mouse lets go of it here.
    pub(crate) fn aim_card(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(lifted) = self.board.motions.lifted.as_mut() else {
            return;
        };
        if lifted.flight.is_some() {
            return;
        }
        lifted.trail.follow(position, now);
        let (row, from) = (lifted.row.clone(), lifted.from.clone());
        let (top, height) = (position.y - lifted.grip.y, lifted.size.height);
        let spot = self.spot_at(position, top, &row, cx).unwrap_or(from);
        let motions = &mut self.board.motions;
        if let Some(lifted) = motions.lifted.as_mut().filter(|lifted| lifted.to != spot) {
            lifted.to = spot.clone();
            motions.place.set(None);
            motions.open_room(&spot, height + px(CARD_GAP));
        }
        cx.notify();
    }

    /// The board went on under a mouse that rests.
    pub(crate) fn aim_again(&mut self, cx: &mut Context<Self>) {
        let lifted = self.board.motions.lifted.as_ref();
        if let Some(position) = lifted.map(|lifted| lifted.trail.position) {
            self.aim_card(position, cx);
        }
        cx.notify();
    }

    fn spot_at(
        &self,
        position: Point<Pixels>,
        top: Pixels,
        row: &VaultPath,
        cx: &App,
    ) -> Option<Spot> {
        if !self.board.area().contains(&position) {
            return None;
        }
        let ready = self.ready(cx)?;
        let away = |bounds: Bounds<Pixels>| (bounds.center().x - position.x).abs();
        let columns = self.board.columns.iter();
        let column = columns.min_by(|left, right| {
            let (left, right) = (away(left.bounds.get()), away(right.bounds.get()));
            left.as_f32().total_cmp(&right.as_f32())
        })?;
        let line = match ready.view().sort.is_empty() {
            true => self.line_at(column, top),
            false => {
                let id = ready.database.id(row.as_str())?;
                line_by_order(id, &column.cards.cards, ready)
            }
        };
        Some(Spot {
            column: column.id.clone(),
            line,
        })
    }

    /// The line whose place without any rooms is the nearest to the top of a card.
    fn line_at(&self, column: &crate::board::Column, top: Pixels) -> usize {
        let cards = &column.cards;
        let first = cards.list.logical_scroll_top().item_ix;
        let Some(mut place) = cards.list.bounds_for_item(first).map(|card| card.top()) else {
            return cards.cards.len();
        };
        let mut nearest = (first, (top - place).abs());
        for line in first..cards.cards.len() {
            let Some(card) = cards.list.bounds_for_item(line) else {
                break;
            };
            place += card.size.height - self.board.motions.room(&column.id, line);
            let distance = (top - place).abs();
            if distance < nearest.1 {
                nearest = (line + 1, distance);
            }
        }
        nearest.0
    }

    /// Lets go of the card, which goes to its room.
    pub(crate) fn drop_card(
        &mut self,
        group: Option<&GroupKey>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let Some(lifted) = self.board.motions.lifted.as_mut() else {
            return;
        };
        if lifted.flight.is_some() {
            return;
        }
        let from = window.mouse_position() - lifted.grip;
        lifted.flight = Some(Flight::new(from, lifted.trail.throw(now), now));
        let (row, from, to) = (lifted.row.clone(), lifted.from.clone(), lifted.to.clone());
        cx.notify();
        if from != to {
            self.keep_order(&row, &to, cx);
        }
        if from.column != to.column {
            let target = self.board.group_of(&to.column, self.ready(cx));
            if let Some(target) = target {
                self.move_to_group(&row, group, &target, cx);
            }
        }
    }

    /// The mouse let go of the card outside of the board, or the person gave up.
    pub(crate) fn return_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let motions = &mut self.board.motions;
        let Some(lifted) = motions.lifted.as_mut().filter(|it| it.flight.is_none()) else {
            return false;
        };
        if lifted.to != lifted.from {
            lifted.to = lifted.from.clone();
            motions.place.set(None);
            let (spot, height) = (lifted.to.clone(), lifted.size.height + px(CARD_GAP));
            motions.open_room(&spot, height);
        }
        cx.stop_active_drag(window);
        self.drop_card(None, window, cx);
        true
    }

    /// Writes the order of the view when the place of the card is not the one that it has there.
    fn keep_order(&self, row: &VaultPath, to: &Spot, cx: &App) {
        let change = || {
            let ready = self.ready(cx)?;
            let column = self.board.columns.iter().find(|it| it.id == to.column)?;
            let (cards, id) = (&column.cards.cards, ready.database.id(row.as_str())?);
            let is_by_hand = ready.view().sort.is_empty();
            if !is_by_hand || line_by_order(id, cards, ready) == to.line {
                return None;
            }
            let (neighbor, is_after) = match cards.get(to.line) {
                Some(next) => (next, false),
                None => (cards.last()?, true),
            };
            let neighbor = ready.path(*neighbor)?;
            let rows = self.rows.read(cx);
            Some(rows.place_row(row, &neighbor, is_after, cx))
        };
        if let Some(change) = change() {
            self.report(language::tr!("The card was not moved"), change, cx);
        }
    }

    /// Moves a card to another group without the mouse. The focus goes with it.
    pub(crate) fn send_card(
        &mut self,
        row: &VaultPath,
        from: &GroupKey,
        to: &GroupKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let now = cx.background_executor().now();
        let flying = self.board.motions.lifted.as_ref();
        let start = flying.and_then(|lifted| Some(lifted.flight.as_ref()?.position()));
        let start = start.or_else(|| self.corner_of(row, from, window, cx));
        if self
            .lift_card(row, from, Point::default(), window, cx)
            .is_none()
        {
            if self.board.motions.lifted.is_none() {
                self.move_to_group(row, Some(from), to, cx);
            }
            return;
        }
        let spot = self.ready(cx).and_then(|ready| {
            let id = ready.database.id(row.as_str())?;
            let mut columns = self.board.columns.iter();
            let index = columns.position(|column| column.id == crate::group::group_id(to))?;
            let column = &self.board.columns[index];
            let line = line_by_order(id, &column.cards.cards, ready);
            let column = column.id.clone();
            Some((index, Spot { column, line }))
        });
        if let Some((index, spot)) = spot {
            let last = self.board.columns[index].cards.cards.len().checked_sub(1);
            if let Some(last) = last {
                self.board.columns[index].cards.show(spot.line.min(last));
            }
            self.board.show_column(index);
            let motions = &mut self.board.motions;
            if let Some(lifted) = &mut motions.lifted {
                lifted.to = spot.clone();
                let start = start.unwrap_or_default();
                lifted.flight = Some(Flight::new(start, Point::default(), now));
                let height = lifted.size.height + px(CARD_GAP);
                motions.open_room(&spot, height);
            }
            self.move_to_group(row, Some(from), to, cx);
        } else {
            self.put_down(window, cx);
            self.move_to_group(row, Some(from), to, cx);
        }
    }

    fn corner_of(
        &self,
        row: &VaultPath,
        group: &GroupKey,
        window: &Window,
        cx: &App,
    ) -> Option<Point<Pixels>> {
        let (spot, _) = self.spot_of(row, group, window, cx)?;
        let column = self.board.column_of(group)?;
        let card = column.cards.list.bounds_for_item(spot.line)?;
        let side = rems_from_px(COLUMN_PADDING).to_pixels(window.rem_size());
        let room = self.board.motions.room(&spot.column, spot.line);
        Some(card.origin + point(side, room))
    }

    /// Whether the change came back from the note. An order that is not by hand can have another
    /// line than the one that the room opened at.
    fn has_arrived(&self, cx: &App) -> bool {
        let arrived = || {
            let (ready, lifted) = (self.ready(cx)?, self.board.motions.lifted.as_ref()?);
            let group = self.board.group_of(&lifted.to.column, Some(ready))?;
            let groups = ready.evaluation.groups().iter();
            let group = groups.into_iter().find(|other| other.key == group)?;
            let id = ready.database.id(lifted.row.as_str())?;
            let line = group.rows.iter().position(|row| *row == id)?;
            Some(line == lifted.to.line || !ready.view().sort.is_empty())
        };
        arrived().unwrap_or(false)
    }

    /// Goes one frame on, and asks for the next one while something moves.
    pub(crate) fn move_cards(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.board.motions.is_held() && !cx.has_active_drag() {
            self.return_card(window, cx);
        }
        let now = cx.background_executor().now();
        self.board.motions.advance(now, cx);
        let motions = &self.board.motions;
        let flight = motions.lifted.as_ref().and_then(|it| it.flight.as_ref());
        let is_down = flight.is_some_and(|flight| {
            let waited = now.duration_since(flight.since);
            let is_near = flight.left.is_near(0.4) && flight.top.is_near(0.4);
            let is_there = match motions.place.get() {
                Some(_) => is_near,
                None => waited.as_secs_f32() > 0.4,
            };
            waited > MOST_WAIT || is_there && self.has_arrived(cx)
        });
        if is_down {
            cx.defer_in(window, |this, window, cx| this.put_down(window, cx));
        }
        match self.board.motions.is_moving() {
            true => window.request_animation_frame(),
            false => self.board.motions.last_frame = None,
        }
    }

    /// Gives the card back to its column.
    fn put_down(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lifted) = self.board.motions.lifted.take_if(|it| it.flight.is_some()) else {
            return;
        };
        let place = self.board.motions.place.take();
        let is_in_sight = place.is_some_and(|place| self.board.area().contains(&place));
        self.board.motions.rooms.clear();
        self.lay_out_board(cx);
        if lifted.focus.is_focused(window) {
            match self.place_of_card(&lifted.row, cx).filter(|_| is_in_sight) {
                Some((column, line)) => self.focus_line(column, line, window, cx),
                None => self.focus_card(&lifted.row, window, cx),
            }
        }
        cx.notify();
    }

    /// The room before a card, or before the button for a new one.
    pub(crate) fn room_view(
        &self,
        column: &str,
        line: usize,
        color: gpui::Hsla,
        cx: &App,
    ) -> Option<Div> {
        let motions = &self.board.motions;
        let height = motions.room(column, line);
        if height <= px(0.) {
            return None;
        }
        let lifted = motions.lifted.as_ref();
        let is_open = lifted.is_some_and(|it| it.to.line == line && it.to.column == column);
        let place = motions.place.clone();
        let fill = is_open.then(|| {
            let keep = canvas(
                move |bounds, _, _| place.set(Some(bounds.origin)),
                |_, (), _, _| {},
            );
            div()
                .relative()
                .size_full()
                .rounded(cx.theme().metrics.radius)
                .bg(color)
                .child(keep.absolute().inset_0())
        });
        let room = div()
            .w_full()
            .h(height)
            .overflow_hidden()
            .px(rems_from_px(COLUMN_PADDING))
            .pb(px(CARD_GAP).min(height));
        Some(room.children(fill))
    }

    /// The card on its way, and the place that has the focus meanwhile.
    pub(crate) fn lifted_view(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let lifted = self.board.motions.lifted.as_ref()?;
        let holder = div().absolute().track_focus(&lifted.focus);
        let Some(flight) = &lifted.flight else {
            return Some(holder);
        };
        let corner = flight.position() - self.board.area().origin;
        let (back, on) = (lifted.row.clone(), lifted.row.clone());
        let step = |this: &mut Self,
                    row: &VaultPath,
                    step,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let lifted = this.board.motions.lifted.as_ref();
            let column = lifted.map(|lifted| lifted.to.column.clone());
            if let Some(column) = column.filter(|_| this.has_arrived(cx)) {
                this.step_to_column(row, &column, step, window, cx);
            }
        };
        let holder = holder
            .key_context(CELL_CONTEXT)
            .on_action(
                cx.listener(move |this, _: &MoveToPreviousGroup, window, cx| {
                    step(this, &back, -1, window, cx);
                }),
            )
            .on_action(cx.listener(move |this, _: &MoveToNextGroup, window, cx| {
                step(this, &on, 1, window, cx);
            }));
        Some(
            holder
                .left(corner.x)
                .top(corner.y)
                .child(self.catchable_face(lifted, cx)?),
        )
    }

    /// The mouse can take the card again before it is down.
    fn catchable_face(
        &self,
        lifted: &Lifted,
        cx: &Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let group = self.board.group_of(&lifted.to.column, self.ready(cx));
        let (row, page) = (DraggedRow::new(&lifted.row, group), cx.weak_entity());
        let face = self.lifted_face(cx)?.id("flying-card");
        Some(face.when(self.has_arrived(cx), |face| {
            face.on_drag(row, move |row, grip, window, cx| {
                HeldCard::lift(&page, row, grip, window, cx)
            })
        }))
    }

    fn lifted_face(&self, cx: &Context<Self>) -> Option<Div> {
        let (ready, lifted) = (self.ready(cx)?, self.board.motions.lifted.as_ref()?);
        let theme = cx.theme();
        let card = self.board_card("lifted".into(), &lifted.row, ready, cx);
        Some(
            div()
                .w(lifted.size.width)
                .rounded(theme.metrics.radius)
                .shadow(theme.menu_shadow().to_vec())
                .child(card),
        )
    }
}

/// The card under the mouse.
pub(crate) struct HeldCard {
    page: WeakEntity<DatabasePage>,
}

impl HeldCard {
    pub fn lift(
        page: &WeakEntity<DatabasePage>,
        row: &DraggedRow,
        grip: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        if let Some(group) = &row.group {
            page.update(cx, |page, cx| {
                page.lift_card(&row.path, group, grip, window, cx);
            })
            .ok();
        }
        cx.new(|_| Self { page: page.clone() })
    }
}

impl Render for HeldCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let face = self.page.update(cx, |page, cx| {
            let is_held = page.board.motions.is_held();
            is_held.then(|| page.lifted_face(cx)).flatten()
        });
        let theme = cx.theme();
        div()
            .text_color(theme.colors.text)
            .text_size(theme.metrics.font_size)
            .theme_font(&theme.fonts.ui)
            .children(face.ok().flatten())
    }
}
