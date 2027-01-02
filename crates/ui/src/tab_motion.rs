use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    AnyElement, App, AppContext, Bounds, ContentMask, Context, Element, ElementId, Entity,
    FontWeight, GlobalElementId, InspectorElementId, IntoElement, LayoutId, ParentElement, Pixels,
    Point, Render, SharedString, SpringConfig, Styled, Window, div, point, prelude::FluentBuilder,
    px,
};

use crate::{
    Icon, IconName, IconSize, Spring, ThemeContext, ThemeFont, rems_from_px, spring,
    tab::TabBarState,
};

const MOVE: SpringConfig = spring(0.34, 0.12);
const RISE: SpringConfig = spring(0.38, 0.24);
const CLOSE: SpringConfig = spring(0.22, 0.);
const APPEAR: SpringConfig = spring(0.12, 0.);

/// The whole width of a tab, in the unit of its spring.
const WHOLE: f32 = 100.;
/// How much of its width a new tab starts with.
const NEW: f32 = 30.;
/// The same for one that lands in the room that was made for it.
const LANDED: f32 = 55.;
/// The room between the tabs for one that comes from another bar.
const LANDING: f32 = 96.;
/// The most speed that a dropped tab keeps, in pixels a second.
const FASTEST: f32 = 900.;
/// What the button for another tab and the free part of the row take at least.
const END: Pixels = px(72.);
/// The longest step, after which a slow frame does not look like a jump.
const LONGEST_STEP: Duration = Duration::from_millis(34);

/// The tabs that the page behind a bar rises into: the active one, and for a moment those that were
/// it. They are known once the bar is laid out, so what is painted in the same frame can use them.
#[derive(Clone, Default)]
pub struct RaisedTabs(Rc<RefCell<Vec<RaisedTab>>>);

#[derive(Clone, Copy, Debug)]
pub struct RaisedTab {
    /// Its edges in the window, as far as they are in sight.
    pub left: Pixels,
    pub right: Pixels,
    /// 1 for a tab at its height, and a little more while it swings.
    pub rise: f32,
}

impl RaisedTabs {
    pub fn get(&self) -> Vec<RaisedTab> {
        self.0.borrow().clone()
    }

    fn add(&self, left: Pixels, right: Pixels, rise: f32, shown: Bounds<Pixels>) {
        let (left, right) = (left.max(shown.left()), right.min(shown.right()));
        if right > left && rise > 0. {
            self.0.borrow_mut().push(RaisedTab { left, right, rise });
        }
    }
}

struct Moving {
    id: ElementId,
    /// How much of its width it has.
    grow: Spring,
    rise: Spring,
    /// How far it is drawn from where it is laid out.
    offset: Spring,
    /// The room before it, which a closed tab left or another one may take.
    room: Spring,
    /// Where it is laid out, from the first tab, and its width.
    left: Pixels,
    width: Pixels,
    /// Its place among the tabs changed, and it still has to come from the old one.
    has_moved: bool,
}

impl Moving {
    fn new(id: ElementId, grow: f32, rise: f32) -> Self {
        Self {
            id,
            grow: Spring::at(grow, MOVE),
            rise: Spring::at(rise, RISE),
            offset: Spring::at(0., MOVE),
            room: Spring::at(0., MOVE),
            left: Pixels::ZERO,
            width: Pixels::ZERO,
            has_moved: false,
        }
    }

    fn center(&self) -> Pixels {
        self.left + self.width / 2.
    }

    fn springs(&mut self) -> [&mut Spring; 4] {
        [
            &mut self.grow,
            &mut self.rise,
            &mut self.offset,
            &mut self.room,
        ]
    }
}

/// A closed tab, whose shape goes down while its room closes.
struct Closed {
    /// The tab after it.
    before: Option<ElementId>,
    rise: Spring,
}

/// A tab of this bar that the user drags.
struct Held {
    id: ElementId,
    /// Where the pointer has it, from its left edge.
    grip: Pixels,
    /// Whether it is among the tabs, and not out of the bar as a card.
    is_in: bool,
    place: usize,
    x: Option<Pixels>,
    velocity: f32,
}

/// Where the tabs of a bar are on the way to their places.
#[derive(Default)]
pub(crate) struct TabMotion {
    tabs: Vec<Moving>,
    end_room: Option<Spring>,
    closed: Option<Closed>,
    held: Option<Held>,
    /// Where a tab of another bar would go.
    gap: Option<usize>,
    /// The whole row of the bar.
    area: Bounds<Pixels>,
    last: Option<Instant>,
    step: Duration,
}

/// How a tab is laid out and drawn in a frame.
#[derive(Clone, Copy)]
pub(crate) struct TabLook {
    /// The part of its width that it has.
    pub(crate) grow: f32,
    pub(crate) room: Pixels,
    pub(crate) opacity: f32,
    /// Whether it follows the pointer, over the other tabs.
    pub(crate) is_lifted: bool,
}

impl TabMotion {
    /// Goes on by one frame. Answers whether another one is needed.
    pub(crate) fn advance(
        &mut self,
        ids: &[ElementId],
        active: Option<usize>,
        pointer: Point<Pixels>,
        cx: &App,
    ) -> bool {
        let now = cx.background_executor().now();
        let step = self.last.map(|last| now.duration_since(last));
        self.step = step.unwrap_or_default().min(LONGEST_STEP);
        self.last = Some(now);
        self.step_by(self.step, cx);

        let is_first = self.tabs.is_empty();
        let has_changed = !is_first && !self.tabs.iter().map(|tab| &tab.id).eq(ids);
        if is_first {
            let new = ids.iter().cloned().enumerate();
            let new = new.map(|(index, id)| {
                let rise = if active == Some(index) { 1. } else { 0. };
                Moving::new(id, WHOLE, rise)
            });
            self.tabs = new.collect();
        } else if has_changed {
            self.change(ids);
        }

        let is_dragging = cx.has_active_drag();
        let was_in = self.held.as_ref().map(|held| held.is_in);
        if is_dragging {
            self.follow(pointer);
        } else {
            self.gap = None;
            self.let_go();
        }
        let is_in = self.held.as_ref().map(|held| held.is_in);
        self.aim(active, has_changed || was_in != is_in);
        if cx.reduce_motion() {
            self.step_by(Duration::ZERO, cx);
        }
        self.held.is_some() || !self.is_still()
    }

    fn step_by(&mut self, step: Duration, cx: &App) {
        let tabs = self.tabs.iter_mut().flat_map(Moving::springs);
        let closed = self.closed.iter_mut().map(|closed| &mut closed.rise);
        for spring in tabs.chain(closed).chain(&mut self.end_room) {
            spring.advance(step, cx);
        }
        if self.closed.as_ref().is_some_and(|tab| tab.rise.is_still()) {
            self.closed = None;
        }
    }

    fn is_still(&mut self) -> bool {
        let mut tabs = self.tabs.iter_mut();
        let has_moved =
            tabs.any(|tab| tab.has_moved || tab.springs().iter().any(|spring| !spring.is_still()));
        let has_room = self.end_room.is_some_and(|room| !room.is_still());
        !has_moved && !has_room && self.closed.is_none()
    }

    /// Takes the tabs as they are now. New ones grow, and the others close in on what is gone.
    fn change(&mut self, ids: &[ElementId]) {
        let before = std::mem::take(&mut self.tabs);
        let order = before.iter().filter(|tab| ids.contains(&tab.id));
        let kept = ids
            .iter()
            .filter(|id| before.iter().any(|tab| tab.id == **id));
        let has_moved = !order.map(|tab| &tab.id).eq(kept);

        let mut left = Vec::new();
        let (mut room, mut gone) = (0., None);
        for mut tab in before {
            if !ids.contains(&tab.id) {
                room += tab.room.value() + f32::from(tab.width);
                if tab.rise.value() > 0. {
                    gone = Some(tab.rise.value());
                }
                continue;
            }
            tab.has_moved |= has_moved;
            if room > 0. {
                tab.room = Spring::at(tab.room.value() + room, CLOSE);
                room = 0.;
            }
            if let Some(rise) = gone.take() {
                self.close(Some(tab.id.clone()), rise);
            }
            left.push(tab);
        }
        if room > 0. {
            let end = self.end_room.map_or(0., |room| room.value());
            self.end_room = Some(Spring::at(end + room, CLOSE));
        }
        if let Some(rise) = gone {
            self.close(None, rise);
        }

        let gap = self.gap.take();
        for (index, id) in ids.iter().enumerate() {
            if let Some(known) = left.iter().position(|tab| tab.id == *id) {
                let mut tab = left.swap_remove(known);
                if index > 0 && gap == Some(index - 1) {
                    tab.room = Spring::at(0., MOVE);
                }
                self.tabs.push(tab);
                continue;
            }
            let grow = if gap == Some(index) { LANDED } else { NEW };
            self.tabs.push(Moving::new(id.clone(), grow, 0.));
        }
        if gap.is_some_and(|gap| gap + 1 == ids.len()) {
            self.end_room = None;
        }
    }

    fn close(&mut self, before: Option<ElementId>, rise: f32) {
        let mut rise = Spring::at(rise, CLOSE);
        rise.go_to(0.);
        self.closed = Some(Closed { before, rise });
    }

    /// Says what the springs go to.
    fn aim(&mut self, active: Option<usize>, is_lively: bool) {
        let held = self.held.as_ref();
        let held_index = held.and_then(|held| self.index_of(&held.id));
        let (place, is_in) = held.map_or((0, true), |held| (held.place, held.is_in));
        let width = held_index.map_or(Pixels::ZERO, |index| self.tabs[index].width);
        for (index, tab) in self.tabs.iter_mut().enumerate() {
            let is_out = held_index == Some(index) && !is_in;
            let rise = if active == Some(index) && !is_out {
                1.
            } else {
                0.
            };
            if is_lively || !tab.rise.is_still() {
                tab.rise.go_to(rise);
            } else {
                // Another tab shows at once, because that happens all the time.
                tab.rise = Spring::at(rise, RISE);
            }
            tab.grow.go_to(if is_out { 0. } else { WHOLE });
            tab.room
                .go_to(if self.gap == Some(index) { LANDING } else { 0. });
            let gives_way = match held_index.filter(|_| is_in) {
                Some(held) if index > held && index < place => -width,
                Some(held) if index < held && index >= place => width,
                _ => Pixels::ZERO,
            };
            tab.offset.go_to(f32::from(gives_way));
        }
        let end = if self.gap == Some(self.tabs.len()) {
            LANDING
        } else {
            0.
        };
        if end > 0. || self.end_room.is_some() {
            let room = self.end_room.get_or_insert(Spring::at(0., MOVE));
            room.go_to(end);
            if end == 0. && room.is_still() {
                self.end_room = None;
            }
        }
    }

    fn index_of(&self, id: &ElementId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == *id)
    }

    pub(crate) fn hold(&mut self, id: ElementId, grip: Pixels) {
        let place = self.index_of(&id).unwrap_or_default();
        self.held = Some(Held {
            id,
            grip,
            is_in: true,
            place,
            x: None,
            velocity: 0.,
        });
    }

    /// Whether a tab of this bar is dragged, and among the tabs.
    pub(crate) fn is_held_in(&self) -> bool {
        self.held.as_ref().is_some_and(|held| held.is_in)
    }

    fn follow(&mut self, pointer: Point<Pixels>) {
        let Some(mut held) = self.held.take() else {
            return;
        };
        held.is_in = self.area.contains(&pointer);
        if let Some(index) = self.index_of(&held.id) {
            held.place = self.place_of(index);
        }
        self.held = Some(held);
    }

    /// Where a dragged tab goes: past those of which it covers a half.
    fn place_of(&self, index: usize) -> usize {
        let tab = &self.tabs[index];
        let left = tab.left + px(tab.offset.value());
        let right = left + tab.width;
        let after = self.tabs[index + 1..].iter();
        let passed = after.take_while(|other| right > other.center()).count();
        if passed > 0 {
            return index + 1 + passed;
        }
        let before = self.tabs[..index].iter().rev();
        index - before.take_while(|other| left < other.center()).count()
    }

    fn let_go(&mut self) {
        let Some(held) = self.held.take() else {
            return;
        };
        if let Some(index) = self.index_of(&held.id) {
            let tab = &mut self.tabs[index];
            let velocity = held.velocity.clamp(-FASTEST, FASTEST);
            tab.offset = Spring::at(tab.offset.value(), MOVE).with_velocity(velocity);
        }
    }

    /// Makes room for a tab of another bar, or closes it.
    pub(crate) fn make_room(&mut self, pointer: Option<Point<Pixels>>, first: Pixels) {
        let is_own = self.held.is_some();
        self.gap = pointer
            .filter(|_| !is_own)
            .map(|pointer| self.gap_at(pointer, first));
    }

    /// Where what is dropped here goes among the tabs, of which the first starts at `first`.
    pub(crate) fn drop_at(&self, pointer: Point<Pixels>, first: Pixels) -> usize {
        match &self.held {
            Some(held) => held.place,
            None => self.gap_at(pointer, first),
        }
    }

    fn gap_at(&self, pointer: Point<Pixels>, first: Pixels) -> usize {
        let x = pointer.x - first;
        let tabs = self.tabs.iter();
        tabs.take_while(|tab| tab.center() < x).count()
    }

    pub(crate) fn set_area(&mut self, area: Bounds<Pixels>) {
        self.area = area;
    }

    /// Whether the tab still changes its width.
    pub(crate) fn is_growing(&self, index: usize) -> bool {
        self.tabs.get(index).is_some_and(|tab| !tab.grow.is_still())
    }

    /// Whether tabs that are this wide together have room in the row, beside what is at its end.
    pub(crate) fn has_room(&self, whole: Pixels) -> bool {
        whole <= self.area.size.width - END
    }

    pub(crate) fn end_room(&self) -> Pixels {
        px(self.end_room.map_or(0., |room| room.value()).max(0.))
    }

    pub(crate) fn look(&self, index: usize) -> TabLook {
        let tab = &self.tabs[index];
        let grow = tab.grow.value().max(0.);
        let held = self.held.as_ref().filter(|held| held.id == tab.id);
        TabLook {
            grow: grow / WHOLE,
            room: px(tab.room.value().max(0.)),
            opacity: if held.is_some_and(|held| !held.is_in) {
                0.
            } else {
                ((grow - NEW) / (WHOLE - NEW)).clamp(0., 1.)
            },
            is_lifted: held.is_some_and(|held| held.is_in),
        }
    }

    /// The room before a tab, which is laid out as a part of it.
    fn room_of(&self, id: &ElementId) -> Pixels {
        self.index_of(id)
            .map_or(Pixels::ZERO, |index| self.look(index).room)
    }

    /// Notes where a tab is laid out, and answers how far from there it is drawn.
    fn lay_out(
        &mut self,
        id: &ElementId,
        bounds: Bounds<Pixels>,
        first: Pixels,
        x: Pixels,
    ) -> Pixels {
        let ends = self.tabs.first().zip(self.tabs.last());
        let ends = ends.map(|(start, end)| (start.left + first, end.left + end.width + first));
        let Some(index) = self.index_of(id) else {
            return Pixels::ZERO;
        };
        let tab = &mut self.tabs[index];
        let left = bounds.left() - first;
        if std::mem::take(&mut tab.has_moved) {
            tab.offset.shift(f32::from(tab.left - left));
        }
        (tab.left, tab.width) = (left, bounds.size.width);
        let held = self
            .held
            .as_mut()
            .filter(|held| held.id == *id && held.is_in);
        if let (Some(held), Some((start, end))) = (held, ends) {
            let start = start.max(self.area.left());
            let end = (end.min(self.area.right()) - bounds.size.width).max(start);
            let wanted = x - held.grip;
            let drawn = start.max(wanted.min(end));
            let over = f32::from(wanted - drawn);
            let drawn = drawn + px(over.signum() * over.abs().powf(0.6));
            if let Some(before) = held.x.replace(x)
                && self.step > Duration::ZERO
            {
                let now = f32::from(x - before) / self.step.as_secs_f32();
                held.velocity = held.velocity * 0.7 + now * 0.3;
            }
            tab.offset = Spring::at(f32::from(drawn - bounds.left()), MOVE);
        }
        px(tab.offset.value())
    }
}

/// A tab, or the room after the last one, drawn where its springs have it.
pub(crate) struct Shifted {
    /// `None` for the room after the last tab.
    pub(crate) id: Option<ElementId>,
    pub(crate) state: Entity<TabBarState>,
    pub(crate) raised: Option<RaisedTabs>,
    pub(crate) is_lifted: bool,
    pub(crate) child: Option<AnyElement>,
}

impl Shifted {
    /// A dragged tab may leave the others a little, but not the bar.
    fn mask(&self, window: &Window, cx: &App) -> ContentMask<Pixels> {
        if self.is_lifted {
            let bounds = self.state.read(cx).motion.area;
            ContentMask { bounds }
        } else {
            window.content_mask()
        }
    }

    fn place(&self, bounds: Bounds<Pixels>, window: &Window, cx: &mut App) -> Pixels {
        let pointer = window.mouse_position();
        let shown = self.mask(window, cx).bounds;
        self.state.update(cx, |state, _| {
            let first = state.first();
            let motion = &mut state.motion;
            let room = self.id.as_ref().map(|id| motion.room_of(id));
            let mut bounds = bounds;
            bounds.origin.x += room.unwrap_or_default();
            bounds.size.width -= room.unwrap_or_default();
            let offset = match &self.id {
                Some(id) => motion.lay_out(id, bounds, first, pointer.x),
                None => Pixels::ZERO,
            };
            let Some(raised) = &self.raised else {
                return offset;
            };
            let tab = self.id.as_ref().and_then(|id| motion.index_of(id));
            let tab = tab.map(|index| &motion.tabs[index]);
            if let Some(tab) = tab {
                let left = bounds.left() + offset;
                raised.add(left, left + bounds.size.width, tab.rise.value(), shown);
            }
            if let Some(closed) = motion
                .closed
                .as_ref()
                .filter(|closed| closed.before == self.id)
            {
                let (left, right) = match tab {
                    Some(tab) => (bounds.left() - px(tab.room.value()), bounds.left()),
                    None => (bounds.left(), bounds.right()),
                };
                raised.add(left, right, closed.rise.value(), shown);
            }
            offset
        })
    }
}

impl Element for Shifted {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let child = self.child.get_or_insert_with(|| div().into_any_element());
        (child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let offset = self.place(bounds, window, cx);
        window.with_element_offset(point(offset, Pixels::ZERO), |window| {
            if self.is_lifted
                && let Some(child) = self.child.take()
            {
                let (at, mask) = (window.element_offset(), self.mask(window, cx));
                window.defer_draw(child, at, 0, Some(mask));
            } else if let Some(child) = &mut self.child {
                child.prepaint(window, cx);
            }
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(child) = &mut self.child {
            child.paint(window, cx);
        }
    }
}

/// A dragged tab that is out of its bar. While it is among the tabs, the bar draws it.
pub(crate) struct TabCard {
    label: SharedString,
    icon: Option<IconName>,
    bar: Entity<TabBarState>,
    shown: Spring,
    last: Instant,
}

impl TabCard {
    pub(crate) fn new(
        label: SharedString,
        icon: Option<IconName>,
        bar: Entity<TabBarState>,
        cx: &mut App,
    ) -> Entity<Self> {
        let last = cx.background_executor().now();
        cx.new(|_| Self {
            label,
            icon,
            bar,
            shown: Spring::at(0., APPEAR),
            last,
        })
    }
}

impl Render for TabCard {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = cx.background_executor().now();
        let step = now.duration_since(self.last).min(LONGEST_STEP);
        self.last = now;
        let is_out = !self.bar.read(cx).motion.is_held_in();
        if is_out {
            self.shown.go_to(1.);
            self.shown.advance(step, cx);
            if !self.shown.is_still() {
                window.request_animation_frame();
            }
        } else {
            self.shown = Spring::at(0., APPEAR);
        }
        let theme = cx.theme();
        div().when(is_out, |card| {
            card.flex()
                .items_center()
                .gap(rems_from_px(4.0))
                .max_w(rems_from_px(220.0))
                .h(rems_from_px(34.0))
                .px(rems_from_px(14.0))
                .rounded(rems_from_px(10.0))
                .border_1()
                .border_color(theme.colors.menu_border)
                .bg(theme.colors.background)
                .shadow(theme.elevations.menu.clone())
                .text_color(theme.colors.text)
                .text_size(theme.metrics.font_size)
                .theme_font(&theme.fonts.ui)
                .font_weight(FontWeight::MEDIUM)
                .opacity(self.shown.value())
                .children(self.icon.map(|icon| Icon::new(icon).size(IconSize::Small)))
                .child(div().min_w_0().truncate().child(self.label.clone()))
        })
    }
}

#[cfg(test)]
mod tests {
    use gpui::{TestAppContext, size};

    use super::*;

    const WIDTH: Pixels = px(100.);

    fn ids(names: &[&'static str]) -> Vec<ElementId> {
        names.iter().copied().map(ElementId::from).collect()
    }

    fn laid_out(motion: &mut TabMotion) {
        for index in 0..motion.tabs.len() {
            let id = motion.tabs[index].id.clone();
            let at = point(WIDTH * index as f32, Pixels::ZERO);
            motion.lay_out(&id, Bounds::new(at, size(WIDTH, WIDTH)), px(0.), px(0.));
        }
    }

    #[gpui::test]
    fn a_dragged_tab_goes_past_those_it_covers_by_half(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let mut motion = TabMotion::default();
            motion.advance(&ids(&["a", "b", "c"]), Some(0), Point::default(), cx);
            laid_out(&mut motion);
            let mut place = |index: usize, offset: f32| {
                motion.tabs[index].offset = Spring::at(offset, MOVE);
                motion.place_of(index)
            };
            assert_eq!([place(0, 0.), place(0, 49.), place(0, 51.)], [0, 0, 2]);
            assert_eq!([place(0, 151.), place(0, 400.)], [3, 3]);
            assert_eq!([place(2, -49.), place(2, -51.), place(2, -151.)], [2, 1, 0]);
        });
    }

    #[gpui::test]
    fn a_bar_comes_to_rest_after_a_change(cx: &mut TestAppContext) {
        let mut motion = TabMotion::default();
        let frames = |names: &[&'static str], motion: &mut TabMotion| {
            (0..200).position(|_| {
                let is_moving =
                    cx.update(|cx| motion.advance(&ids(names), Some(0), Point::default(), cx));
                laid_out(motion);
                cx.background_executor
                    .advance_clock(Duration::from_millis(16));
                !is_moving
            })
        };
        assert_eq!(frames(&["a", "b"], &mut motion), Some(0));
        for names in [&["c", "a", "b"][..], &["b", "a"], &["a"], &["a", "b"]] {
            let count = frames(names, &mut motion);
            assert!(count.is_some_and(|count| count > 5), "{names:?}: {count:?}");
        }
    }
}
