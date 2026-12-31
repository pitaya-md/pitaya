use std::collections::HashSet;

use drawing::{Figure, Sheet, turned};
use gpui::{Context, Modifiers, MouseDownEvent, MouseMoveEvent, Pixels, Point, Window};
use ui::Camera;
use uuid::Uuid;

use super::{
    DrawingBoard, Tool,
    cropping::{Sides, part_after},
    writing::measure,
};

/// How far the pointer reaches, on the screen.
const REACH: f64 = 6.;
/// A shorter drag was meant to be a click.
const SHORTEST_DRAG: f64 = 3.;
/// How far the handle that turns is from what is selected, on the screen.
const TURNER: f64 = 22.;
/// The steps in which things turn with shift.
const TURN_STEP: f64 = std::f64::consts::PI / 12.;

/// Between a line with corners and the box around it, on the screen.
const LINE_ROOM: f64 = 12.;
/// How long a part of a line is, on the screen, to get a new corner.
const SHORTEST_PART: f64 = 40.;

type Place = (f64, f64);

/// What the pointer does while its button is down.
pub(super) enum Gesture {
    Pan {
        from: Point<Pixels>,
        camera: Camera,
    },
    Figure {
        id: String,
        figure: Figure,
        from: Place,
    },
    Frame {
        id: String,
        from: Place,
    },
    Freehand {
        id: String,
        points: Vec<Place>,
    },
    Move {
        from: Place,
        ids: HashSet<String>,
    },
    /// Pulls a corner of what is selected, from left to right and from top to bottom.
    Corner {
        corner: (bool, bool),
        area: [f64; 4],
        angle: f64,
        /// From the pointer to the corner when it was pressed.
        grip: Place,
        ids: HashSet<String>,
    },
    Turn {
        center: Place,
        ids: HashSet<String>,
    },
    /// Changes which part of a picture shows. The places are from before it was turned.
    Crop {
        sides: Sides,
        from: Place,
        part: Selected,
        whole: [f64; 4],
    },
    /// Pulls an end or a corner of a line.
    Point {
        id: String,
        index: usize,
        /// How many points the line had.
        count: usize,
        /// Whether the line gets it now.
        is_new: bool,
    },
    Around {
        from: Place,
        to: Place,
        before: HashSet<String>,
    },
    Erase(HashSet<String>),
}

impl Gesture {
    /// Whether it can go on in a drawing that changed elsewhere.
    pub fn fits(&self, sheet: &Sheet, selected: &HashSet<String>) -> bool {
        match self {
            Self::Pan { .. }
            | Self::Figure { .. }
            | Self::Frame { .. }
            | Self::Freehand { .. }
            | Self::Around { .. }
            | Self::Erase(_) => true,
            Self::Move { ids, .. } => ids.is_subset(&sheet.with_framed(selected)),
            Self::Point { id, count, .. } => {
                let points = sheet.points(id);
                selected.contains(id) && points.is_some_and(|points| points.len() == *count)
            }
            // They count on where the elements were.
            Self::Corner { .. } | Self::Turn { .. } | Self::Crop { .. } => false,
        }
    }
}

/// What is selected, as its handles see it.
#[derive(Clone, Copy)]
pub(super) struct Selected {
    pub area: [f64; 4],
    pub angle: f64,
    /// Between the area and its handles, so that those of a line do not cover its points.
    pub room: f64,
}

impl Selected {
    pub fn center(&self) -> Place {
        let [left, top, right, bottom] = self.area;
        ((left + right) / 2., (top + bottom) / 2.)
    }

    /// From the top left one on, clockwise.
    pub fn corners(&self) -> [Place; 4] {
        let [left, top, right, bottom] = self.area;
        let room = self.room;
        let [left, top, right, bottom] = [left - room, top - room, right + room, bottom + room];
        [(left, top), (right, top), (right, bottom), (left, bottom)]
            .map(|corner| turned(corner, self.center(), self.angle))
    }

    /// The handle that turns.
    pub fn turner(&self, zoom: f64) -> Place {
        let above = (self.center().0, self.area[1] - self.room - TURNER / zoom);
        turned(above, self.center(), self.angle)
    }
}

fn sorted([left, top, right, bottom]: [f64; 4]) -> [f64; 4] {
    [
        left.min(right),
        top.min(bottom),
        left.max(right),
        top.max(bottom),
    ]
}

/// With shift, figures are as wide as high, and lines go in one of eight directions.
fn straight(figure: Figure, from: Place, to: Place) -> Place {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    if matches!(figure, Figure::Line | Figure::Arrow) {
        let step = std::f64::consts::FRAC_PI_4;
        let (sin, cos) = ((dy.atan2(dx) / step).round() * step).sin_cos();
        let length = dx * cos + dy * sin;
        return (from.0 + cos * length, from.1 + sin * length);
    }
    let side = dx.abs().max(dy.abs());
    (from.0 + side.copysign(dx), from.1 + side.copysign(dy))
}

impl DrawingBoard {
    pub(super) fn reach(&self) -> f64 {
        REACH / self.zoom()
    }

    /// The box around what is selected.
    pub(super) fn selection(&self) -> Option<Selected> {
        if self.selected.is_empty() {
            return None;
        }
        let sheet = self.draft();
        let only = sheet.only(&self.selected);
        let (area, angle) = match only.and_then(|id| sheet.straight(id)) {
            Some(straight) => straight,
            None => (sheet.bounds(Some(&self.selected))?, 0.),
        };
        let is_line = only.is_some_and(|id| sheet.points(id).is_some());
        let room = if is_line { LINE_ROOM / self.zoom() } else { 0. };
        Some(Selected { area, angle, room })
    }

    /// Whether what is selected can turn. Lines have their ends for that.
    pub(super) fn can_turn(&self) -> bool {
        let only = self.sheet.only(&self.selected);
        self.has_box() && !only.is_some_and(|id| self.sheet.is_frame(id))
    }

    /// The line that is selected alone, and its ends and corners.
    pub(super) fn selected_line(&self) -> Option<(&str, Vec<Place>)> {
        let id = self.sheet.only(&self.selected)?;
        Some((id, self.draft().points(id)?))
    }

    /// Whether there is a box around what is selected. A straight line only has its ends.
    pub(super) fn has_box(&self) -> bool {
        self.selected_line()
            .is_none_or(|(_, points)| points.len() > 2)
    }

    /// Where the selected line can get a new corner, with the number that it gets. An arrow with
    /// right angles has the parts there that can move, and whether they stay where they are. Short
    /// parts have no room for a handle.
    pub(super) fn new_corners(&self) -> Vec<(usize, Place, bool)> {
        let Some((id, points)) = self.selected_line() else {
            return Vec::new();
        };
        let shortest = SHORTEST_PART / self.zoom();
        if self.draft().has_right_angles(id) {
            let parts = self.draft().parts(id).into_iter().enumerate();
            let parts = parts.filter(|(_, part)| part.length >= shortest);
            return parts
                .map(|(index, part)| (index, part.middle, part.is_fixed))
                .collect();
        }
        let parts = points.windows(2).zip(self.draft().middles(id));
        let parts = parts.enumerate().filter(|(_, (part, _))| {
            (part[0].0 - part[1].0).hypot(part[0].1 - part[1].1) >= shortest
        });
        parts
            .map(|(index, (_, middle))| (index + 1, middle, false))
            .collect()
    }

    /// Whether the pointer is at a handle.
    fn is_at(&self, handle: Place, at: Place) -> bool {
        (handle.0 - at.0).hypot(handle.1 - at.1) <= self.reach() * 1.5
    }

    /// The shapes at which the arrow stays that the pointer has.
    pub(super) fn targets(&self) -> impl Iterator<Item = &str> {
        let arrow = match &self.gesture {
            Some(Gesture::Figure { id, .. } | Gesture::Point { id, .. }) => Some(id),
            _ => None,
        };
        let targets = arrow.map(|id| self.draft().targets(id));
        targets.into_iter().flatten().flatten()
    }

    /// Selects what is under the pointer, for the menu.
    pub(super) fn on_menu(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.finish_writing(cx);
        self.focus.focus(window, cx);
        let Some(camera) = self.camera else {
            return;
        };
        let at = camera.scene(event.position, self.view);
        self.pointer = at;
        let line = self.selected_line().and_then(|(id, points)| {
            let inner = points.get(1..points.len() - 1)?.iter();
            let corner = inner.copied().find(|corner| self.is_at(*corner, at))?;
            Some((id.to_owned(), corner))
        });
        self.corner = line;
        let hit = self.hit(at, cx);
        match hit {
            _ if self.corner.is_some() => {}
            Some(hit) if !self.selected.contains(&hit) => {
                self.selected = self.with_rest(&HashSet::from([hit]));
            }
            Some(_) => {}
            None => self.selected.clear(),
        }
        let locked = self.sheet.locked_at(at, self.reach());
        self.locked = locked
            .filter(|_| self.selected.is_empty())
            .map(str::to_owned);
        self.tool = Tool::Select;
        cx.notify();
    }

    /// Lets a part of an arrow that was moved find its place on its own again.
    fn free_part_at(&mut self, at: Place, cx: &mut Context<Self>) -> bool {
        let parts = self.new_corners().into_iter();
        let mut fixed = parts.filter(|(_, middle, is_fixed)| *is_fixed && self.is_at(*middle, at));
        let Some((index, ..)) = fixed.next().filter(|_| !self.is_read_only(cx)) else {
            return false;
        };
        if let Some((id, _)) = self.selected_line() {
            let id = id.to_owned();
            self.change(|sheet| sheet.with_free_part(&id, index), cx);
        }
        true
    }

    /// The picture on top at a point.
    fn picture_at(&self, at: Place, cx: &Context<Self>) -> Option<String> {
        self.hit(at, cx).filter(|id| self.sheet.is_picture(id))
    }

    pub(super) fn on_press(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(camera) = self.camera else {
            return;
        };
        self.pressed_canvas = true;
        self.finish_writing(cx);
        self.focus.focus(window, cx);
        window.prevent_default();
        let at = camera.scene(event.position, self.view);
        if self.problem.is_some() {
            return;
        }
        if self.tool == Tool::Hand {
            self.gesture = Some(Gesture::Pan {
                from: event.position,
                camera,
            });
            return;
        }
        if let Some(gesture) = self.grab_crop(at) {
            self.pointer = at;
            self.gesture = Some(gesture);
            return;
        }
        self.finish_cropping(cx);
        if self.tool == Tool::Select && event.click_count == 2 {
            if self.free_part_at(at, cx) {
                return;
            }
            if let Some(picture) = self.picture_at(at, cx) {
                return self.start_cropping(&picture, cx);
            }
            return match self.frame_named_at(at, cx) {
                Some(frame) => self.edit_name(frame, window, cx),
                None => self.write_inside(at, window, cx),
            };
        }
        let id = || Uuid::new_v4().to_string();
        self.gesture = match self.tool {
            Tool::Hand => None,
            Tool::Text => return self.write_at(at, window, cx),
            Tool::Figure(figure) => Some(Gesture::Figure {
                id: id(),
                figure,
                from: at,
            }),
            Tool::Frame => Some(Gesture::Frame { id: id(), from: at }),
            Tool::Freehand => Some(Gesture::Freehand {
                id: id(),
                points: vec![at],
            }),
            Tool::Eraser => Some(Gesture::Erase(HashSet::new())),
            Tool::Select => self.grab(at, event.modifiers, cx),
        };
        self.pointer = at;
        if matches!(self.tool, Tool::Figure(_) | Tool::Frame | Tool::Freehand) {
            self.selected.clear();
        }
        self.follow_pointer(at, event.modifiers, cx);
    }

    /// What a press does: pull a handle, move an element, or select. Without the permission to
    /// change the drawing it only selects.
    fn grab(&mut self, at: Place, modifiers: Modifiers, cx: &Context<Self>) -> Option<Gesture> {
        let only_selects = self.is_read_only(cx);
        if !only_selects && let Some(gesture) = self.grab_handle(at) {
            return Some(gesture);
        }
        self.grab_element(at, modifiers, cx)
            .filter(|gesture| !only_selects || matches!(gesture, Gesture::Around { .. }))
    }

    fn grab_handle(&self, at: Place) -> Option<Gesture> {
        let is_near = |place: Place| self.is_at(place, at);
        if let Some((id, points)) = self.selected_line() {
            let old = points.iter().position(|point| is_near(*point));
            let new = self.new_corners().into_iter();
            let mut new = new.filter(|(_, middle, _)| is_near(*middle));
            let index = old.or_else(|| new.next().map(|(index, ..)| index));
            if let Some(index) = index {
                return Some(Gesture::Point {
                    id: id.to_owned(),
                    index,
                    count: points.len(),
                    is_new: old.is_none(),
                });
            }
        }
        if let Some(selection) = self.selection().filter(|_| self.has_box()) {
            let ids = self.selected.clone();
            if self.can_turn() && is_near(selection.turner(self.zoom())) {
                let center = selection.center();
                return Some(Gesture::Turn { center, ids });
            }
            if let Some(index) = selection.corners().into_iter().position(is_near) {
                let Selected { area, angle, .. } = selection;
                let place = Selected {
                    room: 0.,
                    ..selection
                };
                let place = place.corners()[index];
                let corner = [(false, false), (true, false), (true, true), (false, true)][index];
                return Some(Gesture::Corner {
                    corner,
                    area,
                    angle,
                    grip: (place.0 - at.0, place.1 - at.1),
                    ids,
                });
            }
        }
        None
    }

    fn grab_element(
        &mut self,
        at: Place,
        modifiers: Modifiers,
        cx: &Context<Self>,
    ) -> Option<Gesture> {
        let hit = self.hit(at, cx);
        let Some(hit) = hit else {
            let before = if modifiers.shift {
                self.selected.clone()
            } else {
                HashSet::new()
            };
            self.selected.clone_from(&before);
            return Some(Gesture::Around {
                from: at,
                to: at,
                before,
            });
        };
        let together = self.with_rest(&HashSet::from([hit.clone()]));
        if modifiers.shift {
            if self.selected.contains(&hit) {
                self.selected.retain(|id| !together.contains(id));
            } else {
                self.selected.extend(together);
            }
        } else if !self.selected.contains(&hit) {
            self.selected = together;
        }
        Some(Gesture::Move {
            from: at,
            ids: self.sheet.with_framed(&self.selected),
        })
    }

    pub(super) fn on_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(camera) = self.camera else {
            return;
        };
        if let Some(Gesture::Pan { from, camera }) = &self.gesture {
            self.camera = Some(camera.moved(event.position - *from));
            cx.notify();
        } else if self.gesture.is_some() {
            let at = camera.scene(event.position, self.view);
            self.follow_pointer(at, event.modifiers, cx);
        }
    }

    /// Makes the draft for where the pointer is.
    pub(super) fn follow_pointer(
        &mut self,
        at: Place,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) {
        let reach = self.reach();
        let before = std::mem::replace(&mut self.pointer, at);
        let sheet = &self.sheet;
        let measure = measure(cx.svg_renderer());
        let is_free = modifiers.platform || modifiers.control;
        let target = |sheet: &Sheet, at: Place| {
            let target = sheet.target_at(at, reach * 2.).filter(|_| !is_free);
            target.map(str::to_owned)
        };
        let is_click = before == at && self.draft.is_none();
        let draft: Option<Sheet> = match &mut self.gesture {
            None | Some(Gesture::Pan { .. }) => None,
            // A click on a handle changes nothing.
            Some(
                Gesture::Corner { .. }
                | Gesture::Turn { .. }
                | Gesture::Crop { .. }
                | Gesture::Point { .. },
            ) if is_click => None,
            Some(Gesture::Figure { id, figure, from }) => {
                let to = if modifiers.shift {
                    straight(*figure, *from, at)
                } else {
                    at
                };
                let drawn = sheet.with_figure(id, *figure, *from, to, &self.style);
                let ends = [target(sheet, *from), target(sheet, to)];
                Some(drawn.bound(id, ends.each_ref().map(Option::as_deref)))
            }
            Some(Gesture::Frame { id, from }) => Some(sheet.with_frame(id, *from, at)),
            Some(Gesture::Freehand { id, points }) => {
                let last = points.last().copied().unwrap_or(at);
                if (last.0 - at.0).hypot(last.1 - at.1) * 3. > reach / 2. {
                    points.push(at);
                }
                Some(sheet.with_freehand(id, points, &self.style))
            }
            Some(Gesture::Move { from, ids }) => {
                let by = (at.0 - from.0, at.1 - from.1);
                (by.0.hypot(by.1) * 2. > reach).then(|| sheet.moved(ids, by))
            }
            Some(Gesture::Corner {
                corner,
                area,
                angle,
                grip,
                ids,
            }) => {
                let before = Selected {
                    area: *area,
                    angle: *angle,
                    room: 0.,
                };
                let at = (at.0 + grip.0, at.1 + grip.1);
                let at = turned(at, before.center(), -*angle);
                // Elements with angles of their own only keep their shape when both sides change
                // alike.
                let is_mixed = sheet.only(ids).is_none() && sheet.has_turned(ids);
                let after = pulled(*area, *corner, at, modifiers.shift || is_mixed);
                let fitted = sheet.fitted(ids, *area, after, &measure);
                let center = Selected {
                    area: after,
                    angle: 0.,
                    room: 0.,
                };
                let center = center.center();
                let moved = turned(center, before.center(), *angle);
                Some(fitted.moved(ids, (moved.0 - center.0, moved.1 - center.1)))
            }
            Some(Gesture::Crop {
                sides,
                from,
                part,
                whole,
            }) => self.cropping.as_ref().map(|cropping| {
                let to = turned(at, part.center(), -part.angle);
                let by = (to.0 - from.0, to.1 - from.1);
                let area = part_after(*sides, part.area, *whole, by, reach);
                sheet.cropped(&cropping.id, cropping.pixels, area)
            }),
            Some(Gesture::Turn { center, ids }) => {
                let straight = sheet.only(ids).and_then(|id| sheet.straight(id));
                let before = straight.map_or(0., |(_, angle)| angle);
                let quarter = std::f64::consts::FRAC_PI_2;
                let mut angle = (at.1 - center.1).atan2(at.0 - center.0) + quarter;
                if modifiers.shift {
                    angle = (angle / TURN_STEP).round() * TURN_STEP;
                }
                Some(sheet.rotated(ids, *center, angle - before))
            }
            Some(Gesture::Point {
                id,
                index,
                count,
                is_new,
            }) => {
                let is_part = *is_new && sheet.has_right_angles(id);
                let points = sheet.points(id).filter(|_| !is_part).unwrap_or_default();
                let other = index.checked_sub(1).unwrap_or(1);
                let to = match points.get(other) {
                    Some(other) if modifiers.shift => straight(Figure::Line, *other, at),
                    _ => at,
                };
                if is_part {
                    Some(sheet.with_part(id, *index, to))
                } else if *is_new {
                    Some(sheet.with_new_point(id, *index, to))
                } else {
                    let moved = sheet.with_point(id, *index, to);
                    let mut ends = sheet.targets(id).map(|id| id.map(str::to_owned));
                    if *index == 0 {
                        ends[0] = target(sheet, to);
                    } else if *index + 1 == *count {
                        ends[1] = target(sheet, to);
                    }
                    Some(moved.bound(id, ends.each_ref().map(Option::as_deref)))
                }
            }
            Some(Gesture::Around {
                from,
                to,
                before: kept,
            }) => {
                *to = at;
                let area = sorted([from.0, from.1, at.0, at.1]);
                let inside = sheet.unlocked(&sheet.together(&sheet.within(area)));
                self.selected = kept.union(&inside).cloned().collect();
                None
            }
            Some(Gesture::Erase(ids)) => {
                let steps = ((at.0 - before.0).hypot(at.1 - before.1) / reach).ceil();
                let steps = steps.clamp(1., 200.);
                for step in 0..=steps as usize {
                    let part = step as f64 / steps;
                    let x = before.0 + (at.0 - before.0) * part;
                    let y = before.1 + (at.1 - before.1) * part;
                    if let Some(id) = sheet.at((x, y), reach) {
                        ids.extend(sheet.together(&HashSet::from([id.to_owned()])));
                    }
                }
                Some(sheet.deleted(&sheet.unlocked(ids)))
            }
        };
        self.draft = draft.map(|draft| draft.arranged(sheet, &measure));
        self.draft_version += 1;
        cx.notify();
    }

    pub(super) fn on_release(&mut self, cx: &mut Context<Self>) {
        let Some(gesture) = self.gesture.take() else {
            return;
        };
        let draft = self.draft.take();
        self.draft_version += 1;
        cx.notify();
        let new = match &gesture {
            Gesture::Pan { .. } => {
                cx.emit(workspace::ItemEvent::Moved);
                None
            }
            Gesture::Figure { id, from, .. } | Gesture::Frame { id, from } => {
                let length = (self.pointer.0 - from.0).hypot(self.pointer.1 - from.1);
                self.tool = Tool::Select;
                if length * self.zoom() < SHORTEST_DRAG {
                    return;
                }
                Some(id.clone())
            }
            _ => None,
        };
        let Some(draft) = draft else {
            return;
        };
        self.settling = draft.changed_from(&self.sheet);
        let draft = match &gesture {
            Gesture::Move { ids, .. } => draft.framed(ids),
            Gesture::Figure { id, .. } | Gesture::Freehand { id, .. } => {
                draft.framed(&HashSet::from([id.clone()]))
            }
            _ => draft,
        };
        self.commit(draft, cx);
        if let Some(id) = new {
            self.selected = HashSet::from([id]);
        }
        self.keep_selection();
    }

    pub(super) fn marquee(&self) -> Option<[f64; 4]> {
        match &self.gesture {
            Some(Gesture::Around { from, to, .. }) => Some(sorted([from.0, from.1, to.0, to.1])),
            _ => None,
        }
    }
}

/// The area after one of its corners went to a point, from left to right and from top to bottom.
fn pulled(area: [f64; 4], corner: (bool, bool), at: Place, is_even: bool) -> [f64; 4] {
    let [mut left, mut top, mut right, mut bottom] = area;
    let (mut x, mut y) = at;
    if is_even {
        let fixed = (
            if corner.0 { left } else { right },
            if corner.1 { top } else { bottom },
        );
        let (width, height) = (right - left, bottom - top);
        let wide = (x - fixed.0).abs() / width.max(1.);
        let high = (y - fixed.1).abs() / height.max(1.);
        let part = wide.max(high);
        let away = |is_after: bool, length: f64| if is_after { length } else { -length };
        x = fixed.0 + away(corner.0, part * width);
        y = fixed.1 + away(corner.1, part * height);
    }
    if corner.0 {
        right = x.max(left + 1.);
    } else {
        left = x.min(right - 1.);
    }
    if corner.1 {
        bottom = y.max(top + 1.);
    } else {
        top = y.min(bottom - 1.);
    }
    [left, top, right, bottom]
}
