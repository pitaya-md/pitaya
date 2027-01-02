//! What elements are to each other: groups, order, frames, the text inside of shapes, and the
//! arrows that stay at them.

use crate::{
    Font, Sheet, Style,
    change::{
        Area, Fields, absolute, bound_to, element, is_hit, is_inside, leave_bindings, line,
        middles, outer_group, set, set_area, set_points, shown_points, unbind,
    },
    elbow::{binding, is_elbowed},
    outline::{Outline, Point},
    scene::{Element, File, Files, Shape, Text, files, turned},
    sheet::around,
    svg::{FRAME_NAME_FONT, FRAME_NAME_SIZE, frame_title, name_area},
};
use language::tr;
use serde::Deserialize;
use serde_json::{Map, Value, json, value::RawValue};
use std::{
    collections::{HashMap, HashSet},
    f64::consts::{SQRT_2, TAU},
    sync::Arc,
};

const CLIPBOARD: &str = "excalidraw/clipboard";
/// More would keep the board busy for too long.
const MOST_PASTED: usize = 5000;
/// Between a shape and an arrow that stays at it.
pub(crate) const GAP: f64 = 5.;
/// Between a shape and the text inside of it.
const PADDING: f64 = 5.;

type Ids = HashSet<String>;
type Index<'a> = HashMap<&'a str, &'a Arc<Element>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Front,
    Forward,
    Backward,
    Back,
}

/// Where copies come.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    /// Around a point.
    At(Point),
    /// Away from where they were.
    By(Point),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Across,
    Down,
}

impl Axis {
    /// Where an area starts and ends.
    fn of(self, [left, top, right, bottom]: Area) -> (f64, f64) {
        match self {
            Self::Across => (left, right),
            Self::Down => (top, bottom),
        }
    }

    fn by(self, distance: f64) -> Point {
        match self {
            Self::Across => (distance, 0.),
            Self::Down => (0., distance),
        }
    }
}

/// What elements get in line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The left or upper one.
    Start,
    Center,
    End,
}

#[derive(Deserialize)]
struct Clipboard {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    elements: Value,
    files: Option<Box<RawValue>>,
}

/// Why nothing came from the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NotPasted {
    #[error("{}", tr!("the clipboard has no elements of a drawing"))]
    NotElements,
    #[error("{}", tr!("nothing of the copied drawing can come into this one"))]
    NothingFits,
    #[error("{}", tr!("more than {MOST_PASTED} elements cannot be pasted at once"))]
    TooMany,
}

fn is_frame(element: &Element) -> bool {
    matches!(element.shape, Shape::Frame { .. })
}

fn has_room(element: &Element) -> bool {
    matches!(
        element.shape,
        Shape::Rectangle | Shape::Diamond | Shape::Ellipse
    )
}

fn holds_text(element: &Element) -> bool {
    has_room(element) || matches!(element.shape, Shape::Arrow(_))
}

/// Where the text of a line has its center: at its middle corner, or halfway along its middle part.
fn label_place(element: &Element) -> Option<Point> {
    let points = shown_points(element);
    let middle = points.len() / 2;
    if points.len() % 2 == 1 {
        return points.get(middle).copied();
    }
    middles(element).get(middle.checked_sub(1)?).copied()
}

/// How long the lines of a text on an arrow can be, as in Excalidraw.
fn label_width(line: &Element, font_size: f64) -> f64 {
    const PART: f64 = 0.7;
    const LETTERS: f64 = 11.;
    let [left, _, right, _] = line.bounds();
    ((right - left) * PART).max(font_size * LETTERS)
}

fn inner_text(element: &Element) -> Option<(&Text, &str)> {
    match &element.shape {
        Shape::Text(text) => Some((text, text.container_id.as_deref()?)),
        _ => None,
    }
}

/// The shapes that know of an element: the one around a text, and those at the ends of an arrow.
fn partners(element: &Element) -> Vec<&str> {
    if let Some((_, container)) = inner_text(element) {
        return vec![container];
    }
    let ends = line(element).map(|line| [&line.start_binding, &line.end_binding]);
    ends.into_iter().flatten().filter_map(bound_to).collect()
}

/// An arrow that aims at the center of a shape, and stops at its edge.
fn aims_at(binding: &Value) -> Option<&str> {
    let focus = binding.get("focus")?.as_f64()?;
    (focus.abs() < 0.001).then(|| bound_to(binding))?
}

/// Where a line from a point to the center of a shape stops.
pub(crate) fn edge(shape: &Element, from: Point, gap: f64) -> Option<Point> {
    let center = shape.center();
    let (x, y) = shape.turned(from, -shape.angle);
    let (dx, dy) = (x - center.0, y - center.1);
    let [left, top, right, bottom] = shape.bounds();
    let wide = ((right - left) / 2.).max(f64::EPSILON);
    let high = ((bottom - top) / 2.).max(f64::EPSILON);
    let (across, down) = (dx.abs() / wide, dy.abs() / high);
    let length = match shape.shape {
        Shape::Ellipse => across.hypot(down),
        Shape::Diamond => across + down,
        _ => across.max(down),
    };
    // From inside there is no edge on the way.
    if length <= 1. {
        return None;
    }
    let part = 1. / length + gap / dx.hypot(dy);
    let part = part.min(1.);
    let place = (center.0 + dx * part, center.1 + dy * part);
    Some(shape.turned(place, shape.angle))
}

/// The room for text inside of a shape.
fn room([left, top, right, bottom]: Area, shape: &Shape) -> Area {
    let (width, height) = (right - left, bottom - top);
    let part = match shape {
        Shape::Ellipse => (1. - SQRT_2 / 2.) / 2.,
        Shape::Diamond => 0.25,
        _ => 0.,
    };
    let (x, y) = (width * part + PADDING, height * part + PADDING);
    [left + x, top + y, right - x, bottom - y]
}

/// How high a shape is that has room for a text.
fn height_around(text: f64, shape: &Shape) -> f64 {
    let height = text + 2. * PADDING;
    match shape {
        Shape::Ellipse => height * SQRT_2,
        Shape::Diamond => height * 2.,
        _ => height,
    }
}

/// Breaks lines between words, and words that are longer than a line.
fn wrapped(text: &str, width: f64, measure: impl Fn(&str) -> f64) -> String {
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        let mut line = String::new();
        for word in paragraph.split(' ') {
            let longer = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if measure(&longer) <= width {
                line = longer;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
            }
            if measure(word) <= width {
                line = word.to_owned();
                continue;
            }
            for character in word.chars() {
                line.push(character);
                if measure(&line) > width && line.chars().count() > 1 {
                    line.pop();
                    lines.push(std::mem::replace(&mut line, character.to_string()));
                }
            }
        }
        lines.push(line);
    }
    lines.join("\n")
}

fn with_partner(fields: &mut Fields, id: &str, kind: &str, is_there: bool) {
    let mut bound = match fields.remove("boundElements") {
        Some(Value::Array(bound)) => bound,
        _ => Vec::new(),
    };
    bound.retain(|partner| partner.get("id").and_then(Value::as_str) != Some(id));
    if is_there {
        bound.push(json!({ "id": id, "type": kind }));
    }
    fields.insert("boundElements".into(), bound.into());
}

impl Sheet {
    fn index(&self) -> Index<'_> {
        self.elements()
            .map(|element| (element.id.as_str(), element))
            .collect()
    }

    /// Takes in what is inside of the frames among the elements.
    pub fn with_framed(&self, ids: &Ids) -> Ids {
        let framed = self.elements().filter(|element| {
            let frame = element.frame_id.as_ref();
            frame.is_some_and(|frame| ids.contains(frame))
        });
        let framed: Ids = framed.map(|element| element.id.clone()).collect();
        let mut all = self.together(&framed);
        all.extend(ids.iter().cloned());
        all
    }

    /// Those that are not locked. Text inside of a shape goes by the lock of the shape.
    pub fn unlocked(&self, ids: &Ids) -> Ids {
        let index = self.index();
        let is_locked = |element: &Element| {
            let container = inner_text(element).and_then(|(_, id)| index.get(id));
            container.map_or(element.locked, |container| container.locked)
        };
        let elements = self.elements();
        let free = elements.filter(|element| ids.contains(&element.id) && !is_locked(element));
        free.map(|element| element.id.clone()).collect()
    }

    /// Deletes elements. What is in a frame stays, and arrows stay where they are.
    pub fn deleted(&self, ids: &Ids) -> Self {
        let is_gone = |id: Option<&str>| id.is_some_and(|id| ids.contains(id));
        let left: Ids = self
            .elements()
            .filter(|element| {
                is_gone(element.frame_id.as_deref())
                    || partners(element).into_iter().any(|id| ids.contains(id))
            })
            .map(|element| element.id.clone())
            .collect();
        self.without(ids).map(&left, |element, fields| {
            if is_gone(element.frame_id.as_deref()) {
                fields.insert("frameId".into(), Value::Null);
            }
            let line = line(element);
            if is_gone(line.and_then(|line| bound_to(&line.start_binding))) {
                unbind(fields, "startBinding");
            }
            if is_gone(line.and_then(|line| bound_to(&line.end_binding))) {
                unbind(fields, "endBinding");
            }
        })
    }

    /// Makes one group of elements.
    pub fn grouped(&self, ids: &Ids, group: &str) -> Self {
        self.map(ids, |element, fields| {
            let mut groups = element.group_ids.as_array().cloned().unwrap_or_default();
            groups.push(json!(group));
            fields.insert("groupIds".into(), groups.into());
        })
    }

    /// Whether elements belong to a group.
    pub fn has_group(&self, ids: &Ids) -> bool {
        let mut elements = self.elements();
        elements.any(|element| ids.contains(&element.id) && outer_group(element).is_some())
    }

    /// Takes the outermost groups of elements apart.
    pub fn ungrouped(&self, ids: &Ids) -> Self {
        self.map(&self.together(ids), |element, fields| {
            if let Some(mut groups) = element.group_ids.as_array().cloned() {
                groups.pop();
                fields.insert("groupIds".into(), groups.into());
            }
        })
    }

    /// What moves as one when elements get in line: groups, and elements with their text. An arrow
    /// between shapes follows them. Frames stay where they are, as in Excalidraw.
    fn units(&self, ids: &Ids) -> Vec<(Ids, Area)> {
        if ids.iter().any(|id| self.is_frame(id)) {
            return Vec::new();
        }
        let mut units: HashMap<String, Ids> = HashMap::new();
        for element in self.elements().filter(|element| ids.contains(&element.id)) {
            let group = outer_group(element);
            let is_bound =
                line(element).is_some() && partners(element).into_iter().any(|id| ids.contains(id));
            if is_bound && group.is_none() {
                continue;
            }
            let container = inner_text(element).map(|(_, container)| container);
            let container = container.and_then(|id| self.element(id));
            if container.is_some_and(|it| line(it).is_some()) && group.is_none() {
                continue;
            }
            let name = container.map_or(&element.id, |container| &container.id);
            let name = group.unwrap_or_else(|| name.clone());
            units.entry(name).or_default().insert(element.id.clone());
        }
        let units = units.into_values();
        let units =
            units.filter_map(|unit| Some((self.together(&unit), self.bounds(Some(&unit))?)));
        units.collect()
    }

    /// How many things among elements can get in line.
    pub fn count_units(&self, ids: &Ids) -> usize {
        self.units(ids).len()
    }

    /// Brings one edge or the center of elements in line, with the box around all of them.
    pub fn aligned(&self, ids: &Ids, axis: Axis, edge: Edge) -> Self {
        let units = self.units(ids);
        let sides = || units.iter().map(|(_, area)| axis.of(*area));
        let start = sides().map(|(start, _)| start).fold(f64::MAX, f64::min);
        let end = sides().map(|(_, end)| end).fold(f64::MIN, f64::max);
        units.iter().fold(self.clone(), |sheet, (unit, area)| {
            let (from, to) = axis.of(*area);
            let by = match edge {
                Edge::Start => start - from,
                Edge::Center => (start + end - from - to) / 2.,
                Edge::End => end - to,
            };
            sheet.moved(unit, axis.by(by))
        })
    }

    /// Puts the same room between elements. The first and the last one stay. When there is no
    /// room, it is their centers that get the same distance.
    pub fn distributed(&self, ids: &Ids, axis: Axis) -> Self {
        let mut units = self.units(ids);
        let center = |area: Area| {
            let (from, to) = axis.of(area);
            (from + to) / 2.
        };
        units.sort_by(|(_, one), (_, other)| center(*one).total_cmp(&center(*other)));
        let ([(_, first), .., (_, last)], steps) = (&units[..], units.len().saturating_sub(1))
        else {
            return self.clone();
        };
        let length = |area: Area| {
            let (from, to) = axis.of(area);
            to - from
        };
        let taken: f64 = units.iter().map(|(_, area)| length(*area)).sum();
        let room = (axis.of(*last).1 - axis.of(*first).0 - taken) / steps as f64;
        let step = (center(*last) - center(*first)) / steps as f64;
        let mut next = axis.of(*first).0;
        let mut sheet = self.clone();
        for (index, (unit, area)) in units.iter().enumerate() {
            let by = if room < 0. {
                center(*first) + step * index as f64 - center(*area)
            } else {
                next - axis.of(*area).0
            };
            next += length(*area) + room;
            sheet = sheet.moved(unit, axis.by(by));
        }
        sheet
    }

    pub fn ordered(&self, ids: &Ids, order: Order) -> Self {
        self.placed(ids, |staying, is_moving| {
            let behind = |end: usize| is_moving[..end].iter().filter(|moves| !**moves).count();
            let unit = |at: usize| match staying[at] {
                Some(id) => self.together(&HashSet::from([id.to_owned()])),
                None => HashSet::new(),
            };
            let is_in = |unit: &Ids, id: &Option<&str>| id.is_some_and(|id| unit.contains(id));
            match order {
                Order::Back => 0,
                Order::Front => staying.len(),
                Order::Forward => {
                    let last = is_moving.iter().rposition(|moves| *moves).unwrap_or(0);
                    let next = behind(last);
                    if next >= staying.len() {
                        return next;
                    }
                    let unit = unit(next);
                    let top = staying.iter().rposition(|id| is_in(&unit, id));
                    top.map_or(next, |top| top.max(next)) + 1
                }
                Order::Backward => {
                    let first = is_moving.iter().position(|moves| *moves).unwrap_or(0);
                    let Some(next) = behind(first).checked_sub(1) else {
                        return 0;
                    };
                    let unit = unit(next);
                    let bottom = staying.iter().position(|id| is_in(&unit, id));
                    bottom.map_or(next, |bottom| bottom.min(next))
                }
            }
        })
    }

    /// Elements and their files as Excalidraw puts them on the clipboard.
    pub fn copied(&self, ids: &Ids) -> String {
        let elements: Vec<_> = self.sources(ids).collect();
        let elements = elements.join(",");
        let files: Vec<_> = self
            .files_of(ids)
            .map(|(id, file)| format!("{}:{}", json!(id), file.source))
            .collect();
        let files = files.join(",");
        format!(r#"{{"type":"{CLIPBOARD}","elements":[{elements}],"files":{{{files}}}}}"#)
    }

    /// Adds what `copied` or Excalidraw put on the clipboard, and says what is new. An image
    /// without its picture stays out.
    pub fn pasted(
        &self,
        text: &str,
        place: Place,
        mut new_id: impl FnMut() -> String,
    ) -> Result<(Self, Ids), NotPasted> {
        let clipboard = serde_json::from_str::<Clipboard>(text).ok();
        let clipboard = clipboard.filter(|clipboard| clipboard.kind == CLIPBOARD);
        let clipboard = clipboard.ok_or(NotPasted::NotElements)?;
        let files = files(clipboard.files.as_deref(), &Files::default());
        let copied = match clipboard.elements {
            Value::Array(copied) => copied,
            _ => return Err(NotPasted::NothingFits),
        };
        if copied.len() > MOST_PASTED {
            return Err(NotPasted::TooMany);
        }
        let elements: Vec<(Element, Map<String, Value>)> = copied
            .into_iter()
            .filter_map(|value| {
                let element = serde_json::from_value::<Element>(value.clone()).ok()?;
                let has_picture = match &element.shape {
                    Shape::Image { file_id, .. } => {
                        let id = file_id.as_deref();
                        id.is_some_and(|id| self.has_file(id) || files.contains_key(id))
                    }
                    _ => true,
                };
                let Value::Object(fields) = value else {
                    return None;
                };
                (element.is_shown() && has_picture).then_some((element, fields))
            })
            .collect();
        let corners = elements
            .iter()
            .flat_map(|(element, _)| element.turned_corners());
        let [left, top, right, bottom] = around(corners).ok_or(NotPasted::NothingFits)?;
        let (dx, dy) = match place {
            Place::By(by) => by,
            Place::At((x, y)) => (x - (left + right) / 2., y - (top + bottom) / 2.),
        };
        let ids: HashMap<String, String> = elements
            .iter()
            .map(|(element, _)| (element.id.clone(), new_id()))
            .collect();
        // The same id can stand for another picture here.
        let mut new_files: HashMap<String, (String, File)> = HashMap::new();
        for (element, _) in &elements {
            if let Shape::Image {
                file_id: Some(id), ..
            } = &element.shape
                && let Some(file) = files.get(id)
                && !new_files.contains_key(id)
                && !self.has_same_file(id, file)
            {
                let new = if self.has_file(id) {
                    new_id()
                } else {
                    id.clone()
                };
                new_files.insert(id.clone(), (new, file.clone()));
            }
        }
        let mut groups: HashMap<String, String> = HashMap::new();
        let mut added = Vec::new();
        let mut new = HashSet::new();
        for (element, mut fields) in elements {
            // Two elements with the same id would be one from now on.
            let id = match ids.get(&element.id) {
                Some(id) if !element.id.is_empty() && !new.contains(id) => id.clone(),
                _ => new_id(),
            };
            let renamed = |old: Option<&str>| old.and_then(|old| ids.get(old));
            fields.insert("id".into(), json!(id));
            fields.remove("index");
            set(&mut fields, "x", element.x + dx);
            set(&mut fields, "y", element.y + dy);
            fields.insert(
                "frameId".into(),
                json!(renamed(element.frame_id.as_deref())),
            );
            if let Some((_, container)) = inner_text(&element) {
                fields.insert("containerId".into(), json!(renamed(Some(container))));
            }
            if let Shape::Image {
                file_id: Some(id), ..
            } = &element.shape
                && let Some((new, _)) = new_files.get(id)
            {
                fields.insert("fileId".into(), json!(new));
            }
            let old_groups = element.group_ids.as_array().into_iter().flatten();
            let new_groups: Vec<_> = old_groups
                .filter_map(Value::as_str)
                .map(|old| {
                    let new = groups.entry(old.to_owned()).or_insert_with(&mut new_id);
                    json!(new)
                })
                .collect();
            fields.insert("groupIds".into(), new_groups.into());
            for name in ["startBinding", "endBinding"] {
                let old = fields.get(name).and_then(bound_to).map(str::to_owned);
                match (renamed(old.as_deref()), fields.get_mut(name)) {
                    (Some(new), Some(Value::Object(binding))) => {
                        binding.insert("elementId".into(), json!(new));
                    }
                    _ => unbind(&mut fields, name),
                }
            }
            if let Some(Value::Array(bound)) = fields.get_mut("boundElements") {
                bound.retain_mut(|partner| {
                    let old = partner.get("id").and_then(Value::as_str);
                    let Some(new) = renamed(old).cloned() else {
                        return false;
                    };
                    partner["id"] = json!(new);
                    true
                });
            }
            added.push(fields);
            new.insert(id);
        }
        let new_files = new_files.into_values();
        Ok((self.with_all(&added).with_files(new_files), new))
    }

    /// Turns elements around a point. Frames do not turn.
    pub fn rotated(&self, ids: &Ids, center: Point, angle: f64) -> Self {
        let turn = |point: Point| turned(point, center, angle);
        self.map(ids, |element, fields| {
            if is_frame(element) {
                return;
            }
            if line(element).is_some_and(is_elbowed)
                && let [first, .., last] = shown_points(element)[..]
            {
                // It finds a new way between its ends.
                fields.insert("angle".into(), json!(0));
                set_points(fields, &[turn(first), turn(last)]);
            } else if line(element).is_some() && element.points().len() == 2 && element.angle == 0.
            {
                let points: Vec<_> = absolute(element).into_iter().map(turn).collect();
                set_points(fields, &points);
            } else {
                let (before, after) = (element.center(), turn(element.center()));
                set(fields, "x", element.x + after.0 - before.0);
                set(fields, "y", element.y + after.1 - before.1);
                let angle = (element.angle + angle).rem_euclid(TAU);
                fields.insert("angle".into(), json!((angle * 1e5).round() / 1e5));
            }
            leave_bindings(element, fields, ids);
        })
        .with_ends(ids, turn)
    }

    /// The only element among some, apart from the text inside of it.
    pub fn only(&self, ids: &Ids) -> Option<&str> {
        let mut elements = self.elements().filter(|element| {
            let container = inner_text(element).map(|(_, container)| container);
            ids.contains(&element.id) && !container.is_some_and(|id| ids.contains(id))
        });
        let (only, None) = (elements.next()?, elements.next()) else {
            return None;
        };
        Some(&only.id)
    }

    /// The box around an element before it was turned, and its angle.
    pub fn straight(&self, id: &str) -> Option<(Area, f64)> {
        let element = self.element(id)?;
        Some((element.bounds(), element.angle))
    }

    pub fn is_frame(&self, id: &str) -> bool {
        self.element(id).is_some_and(|element| is_frame(element))
    }

    /// The name of a frame, or the one that shows when it has none.
    pub fn frame_name(&self, id: &str) -> Option<&str> {
        match &self.element(id)?.shape {
            Shape::Frame { name } => Some(frame_title(name.as_deref())),
            _ => None,
        }
    }

    /// Gives a frame a name, or takes it away when there is no text.
    pub fn with_frame_name(&self, id: &str, name: &str) -> Self {
        let name = Some(name.trim()).filter(|name| !name.is_empty());
        self.map(&Ids::from([id.to_owned()]), |element, fields| {
            if is_frame(element) {
                fields.insert("name".into(), json!(name));
            }
        })
    }

    /// Where the name of a frame has room.
    pub fn name_area(&self, id: &str) -> Option<[f64; 4]> {
        let element = self.element(id).filter(|element| is_frame(element))?;
        Some(name_area(element))
    }

    /// The frame that has its name at a point.
    pub fn frame_named_at(
        &self,
        point: Point,
        measure: impl Fn(&str, &Font) -> f64,
    ) -> Option<&str> {
        let mut elements = self.elements().rev();
        let frame = elements.find(|element| {
            let Shape::Frame { name } = &element.shape else {
                return false;
            };
            let [left, top, right, bottom] = name_area(element);
            let is_in_room = left <= point.0 && point.0 <= right && top <= point.1;
            let font = Font {
                family: FRAME_NAME_FONT,
                size: FRAME_NAME_SIZE,
            };
            is_in_room
                && point.1 <= bottom
                && !element.locked
                && point.0 <= left + measure(frame_title(name.as_deref()), &font)
        })?;
        Some(&frame.id)
    }

    /// Adds a frame around what is inside of an area.
    pub fn with_frame(&self, id: &str, from: Point, to: Point) -> Self {
        let Some(area) = around([from, to]) else {
            return self.clone();
        };
        let style = Style {
            stroke: "#bbb".into(),
            ..Style::default()
        };
        let mut fields = element(id, "frame", &style);
        set_area(&mut fields, area);
        fields.insert("name".into(), Value::Null);
        fields.insert("roughness".into(), json!(0));
        let free: Ids = self
            .elements()
            .filter(|element| element.frame_id.is_none() && !is_frame(element))
            .map(|element| element.id.clone())
            .collect();
        let inside: Ids = self.within(area).intersection(&free).cloned().collect();
        self.map(&self.together(&inside), |_, fields| {
            fields.insert("frameId".into(), json!(id));
        })
        .with(&fields)
    }

    /// Puts elements into the frames where they are now, and out of those where they are not.
    pub fn framed(&self, ids: &Ids) -> Self {
        let index = self.index();
        let frames: Vec<_> = self
            .elements()
            .filter(|element| is_frame(element))
            .collect();
        let frame_of = |element: &Element| {
            let container = inner_text(element).and_then(|(_, id)| index.get(id));
            let (x, y) = container.map_or(element.center(), |it| it.center());
            let mut frames = frames.iter().rev();
            let frame = frames.find(|frame| {
                let [left, top, right, bottom] = frame.bounds();
                x >= left && x <= right && y >= top && y <= bottom
            });
            frame.map(|frame| frame.id.clone())
        };
        self.map(ids, |element, fields| {
            let frame = frame_of(element);
            if !is_frame(element) && element.frame_id != frame {
                fields.insert("frameId".into(), json!(frame));
            }
        })
    }

    /// The shape at a point that can have text inside.
    pub fn container_at(&self, point: Point, reach: f64) -> Option<&str> {
        let mut elements = self.elements().rev();
        let element = elements.find(|element| {
            let is_there = match element.shape {
                Shape::Arrow(_) => is_hit(element, point, reach),
                _ => has_room(element) && covers(element, point, 0.),
            };
            is_there && !element.locked
        })?;
        Some(&element.id)
    }

    pub fn holds_text(&self, id: &str) -> bool {
        self.element(id).is_some_and(|element| holds_text(element))
    }

    /// The id of the text inside of a shape.
    pub fn inner_text(&self, container: &str) -> Option<&str> {
        let text = self.text_inside(container).next()?;
        Some(&text.id)
    }

    /// The center of an element, or of the text that it can have.
    pub fn middle(&self, id: &str) -> Option<Point> {
        let element = self.element(id)?;
        Some(label_place(element).unwrap_or_else(|| element.center()))
    }

    /// Adds a text inside of a shape. `arranged` breaks it into lines.
    pub fn with_inner_text(&self, id: &str, container: &str, text: &str, style: &Style) -> Self {
        let Some(shape) = self.element(container).filter(|_| !text.trim().is_empty()) else {
            return self.clone();
        };
        let mut fields = element(id, "text", style);
        for (name, value) in [
            ("fontSize", json!(style.font_size)),
            ("fontFamily", json!(style.font.number())),
            ("textAlign", json!("center")),
            ("verticalAlign", json!("middle")),
            ("containerId", json!(container)),
            ("autoResize", json!(true)),
            ("lineHeight", json!(style.font.line_height())),
            ("text", json!(text)),
            ("originalText", json!(text)),
            ("groupIds", shape.group_ids.clone()),
            ("frameId", json!(shape.frame_id)),
        ] {
            fields.insert(name.into(), value);
        }
        if fields["groupIds"].is_null() {
            fields.insert("groupIds".into(), json!([]));
        }
        let ids = HashSet::from([id.to_owned()]);
        self.with(&fields).placed(&ids, |staying, _| {
            let shape = staying.iter().position(|it| *it == Some(container));
            shape.map_or(staying.len(), |shape| shape + 1)
        })
    }

    /// The shape that an arrow would stay at when it ends at a point.
    pub fn target_at(&self, point: Point, reach: f64) -> Option<&str> {
        let mut elements = self.elements().rev();
        let element = elements.find(|element| {
            let can_bind = match &element.shape {
                Shape::Text(text) => text.container_id.is_none(),
                Shape::Image { .. } | Shape::Embeddable => true,
                _ => has_room(element),
            };
            can_bind && !element.locked && !element.id.is_empty() && covers(element, point, reach)
        })?;
        Some(&element.id)
    }

    /// Makes both ends of an arrow stay at shapes, or stay free.
    pub fn bound(&self, arrow: &str, ends: [Option<&str>; 2]) -> Self {
        let is_same = ends[0].is_some() && ends[0] == ends[1];
        self.map(&HashSet::from([arrow.to_owned()]), |element, fields| {
            let Shape::Arrow(line) = &element.shape else {
                return;
            };
            let points = absolute(element);
            let places = [points.first(), points.last()];
            let names = ["startBinding", "endBinding"].into_iter();
            for ((name, target), place) in names.zip(ends).zip(places) {
                let before = fields.get(name).and_then(bound_to);
                let target = target.filter(|_| !is_same);
                if before != target {
                    let shape = target.and_then(|id| self.element(id));
                    let binding = match (is_elbowed(line), shape, place) {
                        (true, Some(shape), Some(place)) => Some(binding(shape, *place)),
                        _ => target.map(|id| json!({ "elementId": id, "focus": 0, "gap": GAP })),
                    };
                    fields.insert(name.into(), json!(binding));
                }
            }
        })
    }

    /// Which shapes the ends of an arrow stay at.
    pub fn targets(&self, arrow: &str) -> [Option<&str>; 2] {
        let line = self.element(arrow).and_then(|element| line(element));
        line.map_or([None, None], |line| {
            [bound_to(&line.start_binding), bound_to(&line.end_binding)]
        })
    }

    /// Brings what depends on other elements up to date after a change: arrows go to the shapes
    /// where they stay, and the text inside of shapes gets lines that fit.
    pub fn arranged(&self, before: &Self, measure: impl Fn(&str, &Font) -> f64) -> Self {
        let aimed = self.linked(before).aimed(&self.changed_from(before));
        // A shape that grew with its text has its edge in another place.
        let grown = aimed.with_lines(before, measure);
        grown.aimed(&grown.changed_from(&aimed))
    }

    /// Each shape has a list of the arrows and the text that belong to it.
    fn linked(&self, before: &Self) -> Self {
        let (old, shapes) = (before.index(), self.index());
        let mut links: HashMap<&str, Vec<(&str, &str, bool)>> = HashMap::new();
        let changed = self.changed_from(before);
        for id in &changed {
            let of = |index: &Index<'_>| index.get(id.as_str()).map(|element| Arc::clone(element));
            let (old, new) = (of(&old), of(&shapes));
            let ids = |element: &Option<Arc<Element>>| -> Ids {
                let partners = element.as_deref().map(partners).unwrap_or_default();
                partners.into_iter().map(str::to_owned).collect()
            };
            let kind = match new.as_deref().map(|element| &element.shape) {
                Some(Shape::Text(_)) => "text",
                _ => "arrow",
            };
            let (old, new) = (ids(&old), ids(&new));
            for shape in old.symmetric_difference(&new) {
                if let Some((shape, _)) = shapes.get_key_value(shape.as_str()) {
                    let is_there = new.contains(*shape);
                    links.entry(shape).or_default().push((id, kind, is_there));
                }
            }
        }
        let shapes: Ids = links.keys().map(|id| (*id).to_owned()).collect();
        self.map(&shapes, |element, fields| {
            for (id, kind, is_there) in links.get(element.id.as_str()).into_iter().flatten() {
                with_partner(fields, id, kind, *is_there);
            }
        })
    }

    fn aimed(&self, changed: &Ids) -> Self {
        let index = self.index();
        let mut moved: HashMap<String, Vec<Point>> = HashMap::new();
        for element in self.elements() {
            let Shape::Arrow(line) = &element.shape else {
                continue;
            };
            let targets = [&line.start_binding, &line.end_binding].map(aims_at);
            let is_concerned = changed.contains(&element.id)
                || targets.iter().flatten().any(|id| changed.contains(*id));
            if !is_concerned || element.angle != 0. || is_elbowed(line) {
                continue;
            }
            let shapes = targets.map(|id| index.get(id?).copied());
            let old = absolute(element);
            if old.len() < 2 {
                continue;
            }
            let last = old.len() - 1;
            let toward = |shape: Option<&Arc<Element>>, next: Point| match shape {
                Some(shape) if last == 1 => shape.center(),
                _ => next,
            };
            let mut points = old.clone();
            let start = shapes[0].and_then(|shape| edge(shape, toward(shapes[1], old[1]), GAP));
            let end =
                shapes[1].and_then(|shape| edge(shape, toward(shapes[0], old[last - 1]), GAP));
            points[0] = start.unwrap_or(old[0]);
            points[last] = end.unwrap_or(old[last]);
            let is_far = |(a, b): (&Point, &Point)| (a.0 - b.0).hypot(a.1 - b.1) > 0.02;
            if points.iter().zip(&old).any(is_far) {
                moved.insert(element.id.clone(), points);
            }
        }
        let ids = moved.keys().cloned().collect();
        self.map(&ids, |element, fields| {
            if let Some(points) = moved.get(&element.id) {
                set_points(fields, points);
            }
        })
        .squared(changed)
    }

    fn with_lines(&self, before: &Self, measure: impl Fn(&str, &Font) -> f64) -> Self {
        let (old, new) = (before.index(), self.index());
        let mut texts: HashMap<String, (String, Area, f64)> = HashMap::new();
        let mut heights: HashMap<String, f64> = HashMap::new();
        for element in self.elements() {
            let Some((text, container)) = inner_text(element) else {
                continue;
            };
            let Some(shape) = new.get(container) else {
                continue;
            };
            let was = old.get(container);
            let words = |element: &Element| {
                let (text, _) = inner_text(element)?;
                Some((text.original().to_owned(), text.font_size, text.font_family))
            };
            let was_text = old.get(element.id.as_str());
            let has_same_words = was_text.is_some_and(|was| words(was) == words(element));
            if line(shape).is_some() {
                let is_same = was.is_some_and(|was| shown_points(was) == shown_points(shape));
                let Some((x, y)) = label_place(shape).filter(|_| !is_same || !has_same_words)
                else {
                    continue;
                };
                let broad = label_width(shape, text.font_size);
                let fits = was.is_some_and(|was| label_width(was, text.font_size) == broad);
                let (lines, width, height) = if fits && has_same_words {
                    (text.text.clone(), element.width, element.height)
                } else {
                    let font = Font {
                        family: crate::svg::font_family(text.font_family),
                        size: text.font_size,
                    };
                    let measure = |line: &str| measure(line, &font);
                    let lines = wrapped(text.original(), broad, measure);
                    let width = lines.split('\n').map(measure).fold(1., f64::max);
                    let height = lines.split('\n').count() as f64 * font.size * text.line_height;
                    (lines, width, height)
                };
                let area = [
                    x - width / 2.,
                    y - height / 2.,
                    x + width / 2.,
                    y + height / 2.,
                ];
                texts.insert(element.id.clone(), (lines, area, 0.));
                continue;
            }
            let size = |shape: &Element| (shape.width, shape.height);
            let is_same = was.is_some_and(|was| size(was) == size(shape)) && has_same_words;
            if is_same || !has_room(shape) {
                continue;
            }
            let font = Font {
                family: crate::svg::font_family(text.font_family),
                size: text.font_size,
            };
            let measure = |line: &str| measure(line, &font);
            let [left, _, right, _] = room(shape.bounds(), &shape.shape);
            let lines = wrapped(text.original(), (right - left).max(1.), measure);
            let width = lines.split('\n').map(measure).fold(1., f64::max);
            let height = lines.split('\n').count() as f64 * font.size * text.line_height;
            let mut bounds = shape.bounds();
            let missing = height_around(height, &shape.shape) - shape.height;
            if missing > 0.01 {
                heights.insert(container.to_owned(), missing);
                // What is turned grows around its center, or else it would move.
                let above = if shape.angle == 0. { 0. } else { missing / 2. };
                bounds[1] -= above;
                bounds[3] += missing - above;
            }
            let [left, top, right, bottom] = room(bounds, &shape.shape);
            let across = match text.text_align {
                crate::scene::TextAlign::Left => 0.,
                crate::scene::TextAlign::Center => 0.5,
                crate::scene::TextAlign::Right => 1.,
            };
            let down = match text.vertical_align.as_str() {
                Some("top") => 0.,
                Some("bottom") => 1.,
                _ => 0.5,
            };
            let x = left + (right - left - width) * across;
            let y = top + (bottom - top - height) * down;
            let center = (x + width / 2., y + height / 2.);
            let (x, y) = shape.turned(center, shape.angle);
            let area = [
                x - width / 2.,
                y - height / 2.,
                x + width / 2.,
                y + height / 2.,
            ];
            texts.insert(element.id.clone(), (lines, area, shape.angle));
        }
        let ids = texts.keys().chain(heights.keys()).cloned().collect();
        self.map(&ids, |element, fields| {
            if let Some((lines, area, angle)) = texts.get(&element.id) {
                let original = inner_text(element).map(|(text, _)| text.original());
                fields.insert("originalText".into(), json!(original));
                fields.insert("text".into(), json!(lines));
                fields.insert("angle".into(), json!(angle));
                set_area(fields, *area);
            }
            if let Some(missing) = heights.get(&element.id) {
                let above = if element.angle == 0. {
                    0.
                } else {
                    missing / 2.
                };
                set(fields, "y", element.y - above);
                set(fields, "height", element.height + missing);
            }
        })
    }
}

/// Whether a point is inside of a shape or near its edge, also when the shape is empty.
fn covers(element: &Element, point: Point, reach: f64) -> bool {
    let local = element.turned(point, -element.angle);
    let outline = Outline::of(element);
    let is_in = outline.is_some_and(|outline| is_inside(&outline.corners(), local));
    is_in || is_hit(element, point, reach)
}
