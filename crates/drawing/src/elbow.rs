//! Arrows that have only right angles. They find a way between their ends, and the parts of it that
//! somebody moved stay where they are. As in Excalidraw, `fixedSegments` names these parts, and
//! `fixedPoint` says where at a shape an end is, in parts of its size.

mod route;

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use crate::{
    Sheet,
    arrange::{GAP, edge},
    change::{Area, Fields, SMALLEST, absolute, bound_to, line, set_points, shown_points, unbind},
    outline::Point,
    scene::{Element, Line, Shape},
    sheet::around,
};
pub(crate) use route::can_change;
use route::{End, Heading, Path, SHORTEST};

/// An end this near to where it belongs is there.
const NOTHING: f64 = 0.02;
/// How far from the middle of a side an end goes to the middle.
const PART_AT_MIDDLE: f64 = 0.05;
const LEAST_AT_MIDDLE: f64 = 5.;
const MOST_AT_MIDDLE: f64 = 80.;

/// A straight part of an arrow with right angles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    pub middle: Point,
    pub length: f64,
    /// Whether it stays where somebody put it.
    pub is_fixed: bool,
}

pub(crate) fn is_elbowed(line: &Line) -> bool {
    line.elbowed == json!(true)
}

fn elbowed(element: &Element) -> Option<&Line> {
    match &element.shape {
        Shape::Arrow(line) => Some(line).filter(|line| is_elbowed(line)),
        _ => None,
    }
}

fn path(element: &Element, line: &Line) -> Path {
    let points = shown_points(element);
    let parts = points.len().saturating_sub(1);
    let mut is_fixed = vec![false; parts];
    for segment in line.fixed_segments.as_array().into_iter().flatten() {
        let index = segment["index"]
            .as_u64()
            .and_then(|index| index.checked_sub(1));
        let index = index.and_then(|index| usize::try_from(index).ok());
        if let Some(part) = index.and_then(|index| is_fixed.get_mut(index)) {
            *part = element.angle == 0.;
        }
    }
    Path { points, is_fixed }
}

fn set_path(fields: &mut Fields, path: &Path) {
    let fixed = path.is_fixed.iter().enumerate();
    let fixed = fixed.filter(|(_, is_fixed)| **is_fixed);
    let fixed: Vec<_> = fixed
        .map(|(index, _)| json!({ "index": index + 1 }))
        .collect();
    let is_free = fixed.is_empty();
    let fixed = if is_free { Value::Null } else { fixed.into() };
    fields.insert("fixedSegments".into(), fixed);
    for name in ["startIsSpecial", "endIsSpecial"] {
        let is_special = if is_free { Value::Null } else { json!(false) };
        fields.insert(name.into(), is_special);
    }
    fields.insert("angle".into(), json!(0));
    set_points(fields, &path.points);
}

/// The fixed parts of an arrow have their own copies of its points.
pub(crate) fn follow_points(fields: &mut Fields) {
    let Some(Value::Array(points)) = fields.get("points") else {
        return;
    };
    let points = points.clone();
    let Some(Value::Array(segments)) = fields.get_mut("fixedSegments") else {
        return;
    };
    segments.retain_mut(|segment| {
        let index = segment["index"].as_u64();
        let index = index.and_then(|index| usize::try_from(index).ok());
        let ends = index.and_then(|end| Some((points.get(end.checked_sub(1)?)?, points.get(end)?)));
        let Some((start, end)) = ends else {
            return false;
        };
        segment["start"] = start.clone();
        segment["end"] = end.clone();
        true
    });
    if segments.is_empty() {
        fields.insert("fixedSegments".into(), Value::Null);
    }
}

fn area(shape: &Element) -> Area {
    around(shape.turned_corners()).unwrap_or_else(|| shape.bounds())
}

/// The side of a shape at which a point is.
fn side_at(shape: &Element, (x, y): Point) -> Heading {
    let [left, top, right, bottom] = area(shape);
    let across = (x - (left + right) / 2.) / (right - left).max(SMALLEST);
    let down = (y - (top + bottom) / 2.) / (bottom - top).max(SMALLEST);
    Heading::along((across, down))
}

/// Where an arrow from the direction of a point ends at a shape. Only the straight sides of a shape
/// have other places than the middle.
fn place_at(shape: &Element, point: Point, prefers_middle: bool) -> Point {
    let side = side_at(shape, point);
    let is_round = matches!(shape.shape, Shape::Ellipse | Shape::Diamond);
    if is_round || shape.angle != 0. {
        let (center, (dx, dy)) = (shape.center(), side.vector());
        let far = shape.width.abs() + shape.height.abs() + 10. * GAP;
        let away = (center.0 + dx * far, center.1 + dy * far);
        return edge(shape, away, GAP).unwrap_or(point);
    }
    let along = |at: f64, start: f64, end: f64| {
        let (middle, length) = ((start + end) / 2., end - start);
        let near = (length * PART_AT_MIDDLE).clamp(LEAST_AT_MIDDLE, MOST_AT_MIDDLE);
        if prefers_middle && (at - middle).abs() < near {
            middle
        } else {
            at.max(start).min(end)
        }
    };
    let [left, top, right, bottom] = shape.bounds();
    match side {
        Heading::Up => (along(point.0, left, right), top - GAP),
        Heading::Down => (along(point.0, left, right), bottom + GAP),
        Heading::Left => (left - GAP, along(point.1, top, bottom)),
        Heading::Right => (right + GAP, along(point.1, top, bottom)),
    }
}

/// Where a point is at a shape, in parts of its size.
fn fixed_point(shape: &Element, point: Point) -> [f64; 2] {
    let (x, y) = shape.turned(point, -shape.angle);
    let [left, top, right, bottom] = shape.bounds();
    [
        (x - left) / (right - left).max(SMALLEST),
        (y - top) / (bottom - top).max(SMALLEST),
    ]
    .map(|part| {
        // Excalidraw does not take exactly one half, because the direction would be open there.
        let part = if (part - 0.5).abs() < 1e-4 {
            0.5001
        } else {
            part
        };
        (part * 1e6).round() / 1e6
    })
}

fn place_of(shape: &Element, binding: &Value) -> Option<Point> {
    let [x, y] = [0, 1].map(|side| binding["fixedPoint"][side].as_f64());
    let [left, top, right, bottom] = shape.bounds();
    let place = (left + (right - left) * x?, top + (bottom - top) * y?);
    Some(shape.turned(place, shape.angle))
}

/// Whether an end is as far from a shape as it should be.
fn is_at_edge(shape: &Element, point: Point) -> bool {
    edge(shape, point, 0.).is_some_and(|edge| {
        let gap = (point.0 - edge.0).hypot(point.1 - edge.1);
        (GAP * 0.5..GAP * 1.6).contains(&gap)
    })
}

pub(crate) fn binding(shape: &Element, end: Point) -> Value {
    let place = place_at(shape, end, true);
    json!({
        "elementId": shape.id,
        "focus": 0,
        "gap": GAP,
        "fixedPoint": fixed_point(shape, place),
    })
}

type FixedPoint = [f64; 2];

struct Bound {
    end: End,
    is_moved: bool,
    /// Where the end is at its shape now, when the drawing says something else.
    fixed_point: Option<FixedPoint>,
}

impl Sheet {
    pub fn has_right_angles(&self, id: &str) -> bool {
        self.element(id)
            .is_some_and(|element| elbowed(element).is_some())
    }

    /// The straight parts of an arrow with right angles, from its start on.
    pub fn parts(&self, id: &str) -> Vec<Part> {
        let Some((element, line)) = self
            .element(id)
            .and_then(|element| Some((element, elbowed(element)?)))
        else {
            return Vec::new();
        };
        let path = path(element, line);
        let parts = path.points.windows(2).zip(path.is_fixed);
        parts
            .map(|(part, is_fixed)| Part {
                middle: route::middle(part[0], part[1]),
                length: (part[1].0 - part[0].0).hypot(part[1].1 - part[0].1),
                is_fixed,
            })
            .collect()
    }

    /// Moves a part of an arrow with right angles to the side, up to a point. It stays there when
    /// the ends move.
    pub fn with_part(&self, id: &str, index: usize, to: Point) -> Self {
        self.with_path(id, None, |path| path.move_part(index, to))
    }

    /// Lets a part of an arrow with right angles find its place on its own again.
    pub fn with_free_part(&self, id: &str, index: usize) -> Self {
        self.with_path(id, None, |path| {
            if let Some(is_fixed) = path.is_fixed.get_mut(index) {
                *is_fixed = false;
            }
        })
    }

    /// Moves one end of an arrow with right angles, which leaves its shape.
    pub(crate) fn with_end(&self, id: &str, is_start: bool, to: Point) -> Self {
        let name = if is_start {
            "startBinding"
        } else {
            "endBinding"
        };
        let free = self.map(&HashSet::from([id.to_owned()]), |_, fields| {
            unbind(fields, name);
        });
        let moved = free.with_path(id, Some((is_start, to)), |_| {});
        // Without a way to there, the end also stays at its shape.
        if moved.is_same(&free) {
            self.clone()
        } else {
            moved
        }
    }

    /// `end` is one that goes to another place.
    fn with_path(&self, id: &str, end: Option<(bool, Point)>, change: impl Fn(&mut Path)) -> Self {
        let ids = HashSet::from([id.to_owned()]);
        self.map(&ids, |element, fields| {
            let Some(line) = elbowed(element) else {
                return;
            };
            let mut path = path(element, line);
            let [mut start, .., mut last] = path.points[..] else {
                return;
            };
            match end {
                Some((true, to)) => start = to,
                Some((false, to)) => last = to,
                None => {}
            }
            change(&mut path);
            let start = self.bound_end(&line.start_binding, start).end;
            let last = self.bound_end(&line.end_binding, last).end;
            if let Some(path) = path.between(start, last) {
                set_path(fields, &path);
            }
        })
    }

    fn bound_end(&self, binding: &Value, at: Point) -> Bound {
        let Some(shape) = bound_to(binding).and_then(|id| self.element(id)) else {
            return Bound {
                end: End::free(at),
                is_moved: false,
                fixed_point: None,
            };
        };
        let known = place_of(shape, binding);
        let is_near = |place: Point| (place.0 - at.0).hypot(place.1 - at.1) < NOTHING;
        let place = match known {
            Some(place) if is_near(place) || is_at_edge(shape, place) => place,
            _ => place_at(shape, known.unwrap_or(at), known.is_none()),
        };
        Bound {
            end: End {
                at: place,
                heading: Some(side_at(shape, place)),
                shape: Some(area(shape)),
            },
            is_moved: !is_near(place),
            fixed_point: (known != Some(place)).then(|| fixed_point(shape, place)),
        }
    }

    /// Brings arrows with right angles up to date after a change of themselves or of the shapes
    /// where they end.
    pub(crate) fn squared(&self, changed: &HashSet<String>) -> Self {
        let mut found: HashMap<&str, (Path, [Option<FixedPoint>; 2])> = HashMap::new();
        for element in self.elements().filter(|element| element.angle == 0.) {
            let Some(line) = elbowed(element).filter(|line| line.points.len() > 1) else {
                continue;
            };
            let bindings = [&line.start_binding, &line.end_binding];
            let mut targets = bindings.into_iter().filter_map(bound_to);
            if !changed.contains(&element.id) && !targets.any(|id| changed.contains(id)) {
                continue;
            }
            let points = absolute(element);
            let [start, end] = [
                self.bound_end(bindings[0], points[0]),
                self.bound_end(bindings[1], points[points.len() - 1]),
            ];
            let path = path(element, line);
            if (start.is_moved || end.is_moved || !path.is_square())
                && let Some(path) = path.between(start.end, end.end)
            {
                let fixed_points = [start.fixed_point, end.fixed_point];
                found.insert(&element.id, (path, fixed_points));
            }
        }
        let ids = found.keys().map(|id| (*id).to_owned()).collect();
        self.map(&ids, |element, fields| {
            let Some((path, fixed_points)) = found.get(element.id.as_str()) else {
                return;
            };
            for (name, fixed_point) in ["startBinding", "endBinding"].iter().zip(fixed_points) {
                if let (Some(fixed_point), Some(Value::Object(binding))) =
                    (fixed_point, fields.get_mut(*name))
                {
                    binding.insert("fixedPoint".into(), json!(fixed_point));
                }
            }
            set_path(fields, path);
        })
    }
}

/// Makes an arrow one with right angles, or one without.
pub(crate) fn set_elbowed(element: &Element, fields: &mut Fields, has_right_angles: bool) {
    let Some(line) = line(element).filter(|line| is_elbowed(line) != has_right_angles) else {
        return;
    };
    fields.insert("elbowed".into(), json!(has_right_angles));
    fields.insert("fixedSegments".into(), Value::Null);
    for name in ["startIsSpecial", "endIsSpecial"] {
        fields.insert(name.into(), Value::Null);
    }
    for (name, binding) in [
        ("startBinding", &line.start_binding),
        ("endBinding", &line.end_binding),
    ] {
        if let Some(id) = bound_to(binding) {
            fields.insert(
                name.into(),
                json!({ "elementId": id, "focus": 0, "gap": GAP }),
            );
        }
    }
    let points = shown_points(element);
    if let [first, .., last] = points[..] {
        fields.insert("angle".into(), json!(0));
        set_points(fields, &[first, last]);
    }
}

/// Whether both ends are so near to one line that there is no corner between them.
pub(crate) fn is_level(from: Point, to: Point) -> bool {
    (from.0 - to.0).abs() < SHORTEST || (from.1 - to.1).abs() < SHORTEST
}
