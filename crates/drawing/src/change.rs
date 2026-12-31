use crate::{
    Sheet,
    elbow::{can_change, follow_points, is_elbowed, set_elbowed},
    outline::{Outline, Point},
    picture::Picture,
    scene::{Element, File, FillStyle, Line, Shape, StrokeStyle},
    sheet::around,
    svg::font_family,
};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

/// The numbers of Excalidraw for round corners.
const ROUND_CORNERS: u32 = 3;
const ROUND_LINE: u32 = 2;
/// Nothing can get smaller, so that it can still be pointed at.
pub(crate) const SMALLEST: f64 = 1.;

pub(crate) type Fields = Map<String, Value>;
pub(crate) type Area = [f64; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Figure {
    Rectangle,
    Diamond,
    Ellipse,
    Line,
    Arrow,
}

/// The fonts that Excalidraw offers. Its older ones only show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontKind {
    #[default]
    HandDrawn,
    Normal,
    Code,
}

impl FontKind {
    /// The numbers of Excalifont, Nunito and Comic Shanns.
    pub(crate) fn number(self) -> u32 {
        match self {
            Self::HandDrawn => 5,
            Self::Normal => 6,
            Self::Code => 8,
        }
    }

    /// The older fonts of Excalidraw count as what came in their place.
    fn of(number: u32) -> Self {
        match number {
            2 | 6 | 9 => Self::Normal,
            3 | 8 => Self::Code,
            _ => Self::HandDrawn,
        }
    }

    pub fn line_height(self) -> f64 {
        match self {
            Self::Normal => 1.35,
            Self::HandDrawn | Self::Code => 1.25,
        }
    }

    pub fn family(self) -> &'static str {
        font_family(self.number())
    }
}

/// How an arrow gets from one end to the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArrowKind {
    #[default]
    Curved,
    Straight,
    /// Only across and down, around the shapes at its ends.
    RightAngles,
}

/// How new elements look.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    pub stroke: String,
    /// `transparent` for none.
    pub background: String,
    pub fill: FillStyle,
    pub stroke_width: f64,
    pub stroke_style: StrokeStyle,
    /// How far lines are from straight: 0, 1 or 2.
    pub roughness: f64,
    /// From 0 to 100.
    pub opacity: f64,
    pub font_size: f64,
    pub font: FontKind,
    pub arrow: ArrowKind,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            stroke: "#1e1e1e".into(),
            background: "transparent".into(),
            fill: FillStyle::Solid,
            stroke_width: 2.,
            stroke_style: StrokeStyle::Solid,
            roughness: 1.,
            opacity: 100.,
            font_size: 20.,
            font: FontKind::default(),
            arrow: ArrowKind::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum StyleChange {
    Stroke(String),
    Background(String),
    Fill(FillStyle),
    StrokeWidth(f64),
    StrokeStyle(StrokeStyle),
    Roughness(f64),
    Opacity(f64),
    FontSize(f64),
    Font(FontKind),
    Arrow(ArrowKind),
}

impl Style {
    pub fn apply(&mut self, change: &StyleChange) {
        match change.clone() {
            StyleChange::Stroke(color) => self.stroke = color,
            StyleChange::Background(color) => self.background = color,
            StyleChange::Fill(fill) => self.fill = fill,
            StyleChange::StrokeWidth(width) => self.stroke_width = width,
            StyleChange::StrokeStyle(style) => self.stroke_style = style,
            StyleChange::Roughness(roughness) => self.roughness = roughness,
            StyleChange::Opacity(opacity) => self.opacity = opacity,
            StyleChange::FontSize(size) => self.font_size = size,
            StyleChange::Font(font) => self.font = font,
            StyleChange::Arrow(kind) => self.arrow = kind,
        }
    }
}

/// What the width of a text depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct Font {
    pub family: &'static str,
    pub size: f64,
}

/// A text of the drawing, for a field that edits it in its place.
#[derive(Clone, Debug, PartialEq)]
pub struct TextAt {
    pub text: String,
    pub at: Point,
    pub width: f64,
    pub font: Font,
    pub line_height: f64,
    pub color: String,
}

/// The JSON of a drawing without elements.
pub fn new_drawing(id: &str, title: &str, updated_at: &str) -> String {
    json!({
        "schema": "cortex.drawing",
        "version": 1,
        "engine": "excalidraw",
        "id": id,
        "title": title,
        "updatedAt": updated_at,
        "scene": {
            "type": "excalidraw",
            "version": 2,
            "source": "cortex",
            "elements": [],
            "appState": { "viewBackgroundColor": "#ffffff" },
            "files": {},
        },
    })
    .to_string()
}

/// Digits that nobody can see would only make notes longer.
pub(crate) fn short(number: f64) -> Value {
    json!((number * 100.).round() / 100.)
}

pub(crate) fn set(fields: &mut Fields, name: &str, number: f64) {
    fields.insert(name.into(), short(number));
}

pub(crate) fn set_area(fields: &mut Fields, [left, top, right, bottom]: Area) {
    set(fields, "x", left);
    set(fields, "y", top);
    set(fields, "width", right - left);
    set(fields, "height", bottom - top);
}

/// Points of the scene. The JSON has them from the first one on.
pub(crate) fn set_points(fields: &mut Fields, points: &[Point]) {
    let Some((start, [left, top, right, bottom])) =
        points.first().zip(around(points.iter().copied()))
    else {
        return;
    };
    let from_start = points
        .iter()
        .map(|(x, y)| json!([short(x - start.0), short(y - start.1)]));
    fields.insert("points".into(), from_start.collect());
    set(fields, "x", start.0);
    set(fields, "y", start.1);
    set(fields, "width", right - left);
    set(fields, "height", bottom - top);
    follow_points(fields);
}

/// A number that makes the lines of an element look different from those of others.
fn seed(id: &str) -> u32 {
    let hash = id.bytes().fold(2_166_136_261_u32, |hash, byte| {
        (hash ^ u32::from(byte)).wrapping_mul(16_777_619)
    });
    (hash >> 1).max(1)
}

pub(crate) fn element(id: &str, kind: &str, style: &Style) -> Fields {
    let fields = json!({
        "id": id,
        "type": kind,
        "x": 0,
        "y": 0,
        "width": 0,
        "height": 0,
        "angle": 0,
        "strokeColor": style.stroke,
        "backgroundColor": style.background,
        "fillStyle": style.fill,
        "strokeWidth": style.stroke_width,
        "strokeStyle": style.stroke_style,
        "roughness": short(style.roughness),
        "opacity": short(style.opacity),
        "groupIds": [],
        "frameId": null,
        "roundness": null,
        "seed": seed(id),
        "version": 1,
        "versionNonce": seed(id),
        "isDeleted": false,
        "boundElements": [],
        "link": null,
        "locked": false,
    });
    match fields {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

pub(crate) fn absolute(element: &Element) -> Vec<Point> {
    let points = element.points().iter();
    points
        .map(|(x, y)| (element.x + x, element.y + y))
        .collect()
}

/// The points of a line where they show, also when it is turned.
pub(crate) fn shown_points(element: &Element) -> Vec<Point> {
    let points = absolute(element).into_iter();
    points
        .map(|point| element.turned(point, element.angle))
        .collect()
}

/// Halfway along each part of a line.
pub(crate) fn middles(element: &Element) -> Vec<Point> {
    let points = shown_points(element);
    let outline = Outline::line(&points, element.is_rounded());
    let parts = 0..points.len().saturating_sub(1);
    parts
        .filter_map(|part| outline.as_ref()?.middle_of(part))
        .collect()
}

pub(crate) fn bound_to(binding: &Value) -> Option<&str> {
    binding.get("elementId")?.as_str()
}

pub(crate) fn line(element: &Element) -> Option<&Line> {
    match &element.shape {
        Shape::Line(line) | Shape::Arrow(line) => Some(line),
        _ => None,
    }
}

fn distance_to(point: Point, from: Point, to: Point) -> f64 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = (dx * dx + dy * dy).max(f64::EPSILON);
    let part = ((point.0 - from.0) * dx + (point.1 - from.1) * dy) / length;
    let part = part.clamp(0., 1.);
    (point.0 - from.0 - part * dx).hypot(point.1 - from.1 - part * dy)
}

pub(crate) fn is_inside(corners: &[Point], (x, y): Point) -> bool {
    let edges = corners.iter().zip(corners.iter().cycle().skip(1));
    let crossings = edges.filter(|(from, to)| {
        (from.1 <= y) != (to.1 <= y)
            && x < from.0 + (y - from.1) / (to.1 - from.1) * (to.0 - from.0)
    });
    crossings.count() % 2 == 1
}

/// Whether a pointer at `point` that reaches this far touches the element.
pub(crate) fn is_hit(element: &Element, point: Point, reach: f64) -> bool {
    let point = element.turned(point, -element.angle);
    let [left, top, right, bottom] = element.bounds();
    let is_near = point.0 >= left - reach
        && point.0 <= right + reach
        && point.1 >= top - reach
        && point.1 <= bottom + reach;
    if !is_near {
        return false;
    }
    let reach = reach + element.stroke_width.clamp(0., 100.) / 2.;
    let is_on = |corners: &[Point]| {
        let mut lines = corners.windows(2);
        lines.any(|line| distance_to(point, line[0], line[1]) <= reach)
            || (corners.len() == 1 && distance_to(point, corners[0], corners[0]) <= reach)
    };
    match &element.shape {
        Shape::Text(_) | Shape::Image { .. } | Shape::Embeddable => true,
        Shape::Frame { .. } => is_on(&[
            (left, top),
            (right, top),
            (right, bottom),
            (left, bottom),
            (left, top),
        ]),
        _ => Outline::of(element).is_some_and(|outline| {
            let corners = outline.corners();
            let is_filled = outline.is_closed && element.background_color.is_some();
            is_on(&corners) || (is_filled && is_inside(&corners, point))
        }),
    }
}

impl Sheet {
    /// Adds a figure that goes from one corner or end to the other.
    pub fn with_figure(
        &self,
        id: &str,
        figure: Figure,
        from: Point,
        to: Point,
        style: &Style,
    ) -> Self {
        let kind = match figure {
            Figure::Rectangle => "rectangle",
            Figure::Diamond => "diamond",
            Figure::Ellipse => "ellipse",
            Figure::Line => "line",
            Figure::Arrow => "arrow",
        };
        let mut fields = element(id, kind, style);
        let corners = match figure {
            Figure::Ellipse => None,
            Figure::Rectangle | Figure::Diamond => Some(ROUND_CORNERS),
            Figure::Arrow if style.arrow != ArrowKind::Curved => None,
            Figure::Line | Figure::Arrow => Some(ROUND_LINE),
        };
        if let Some(corners) = corners {
            fields.insert("roundness".into(), json!({ "type": corners }));
        }
        if matches!(figure, Figure::Line | Figure::Arrow) {
            set_points(&mut fields, &[from, to]);
            let head = (figure == Figure::Arrow).then_some("arrow");
            for (name, value) in [
                ("lastCommittedPoint", Value::Null),
                ("startBinding", Value::Null),
                ("endBinding", Value::Null),
                ("startArrowhead", Value::Null),
                ("endArrowhead", json!(head)),
            ] {
                fields.insert(name.into(), value);
            }
            if figure == Figure::Arrow {
                let has_right_angles = style.arrow == ArrowKind::RightAngles;
                fields.insert("elbowed".into(), json!(has_right_angles));
            }
        } else if let Some(area) = around([from, to]) {
            set_area(&mut fields, area);
        }
        self.with(&fields)
    }

    /// Adds a picture that fills an area.
    pub fn with_picture(&self, id: &str, picture: &Picture, area: Area, created: i64) -> Self {
        let mut fields = element(
            id,
            "image",
            &Style {
                stroke: "transparent".into(),
                ..Style::default()
            },
        );
        set_area(&mut fields, area);
        for (name, value) in [
            ("fileId", json!(id)),
            ("status", json!("saved")),
            ("scale", json!([1, 1])),
            ("crop", Value::Null),
        ] {
            fields.insert(name.into(), value);
        }
        let file = json!({
            "mimeType": picture.mime_type,
            "id": id,
            "dataURL": picture.address,
            "created": created,
        });
        self.with(&fields)
            .with_files([(id.to_owned(), File::new(&file.to_string()))])
    }

    pub fn with_freehand(&self, id: &str, points: &[Point], style: &Style) -> Self {
        let mut fields = element(id, "freedraw", style);
        set_points(&mut fields, points);
        fields.insert("pressures".into(), json!([]));
        fields.insert("simulatePressure".into(), json!(true));
        fields.insert("lastCommittedPoint".into(), Value::Null);
        self.with(&fields)
    }

    /// Adds a text or changes one. One without letters goes away. `measure` gives the width of a
    /// line.
    pub fn with_text(
        &self,
        id: &str,
        at: Point,
        text: &str,
        style: &Style,
        measure: impl Fn(&str, &Font) -> f64,
    ) -> Self {
        let ids = HashSet::from([id.to_owned()]);
        if text.trim().is_empty() {
            return self.without(&ids);
        }
        if !self.contains(id) {
            let mut fields = element(id, "text", style);
            set(&mut fields, "x", at.0);
            set(&mut fields, "y", at.1);
            for (name, value) in [
                ("fontSize", json!(style.font_size)),
                ("fontFamily", json!(style.font.number())),
                ("textAlign", json!("left")),
                ("verticalAlign", json!("top")),
                ("containerId", Value::Null),
                ("autoResize", json!(true)),
                ("lineHeight", json!(style.font.line_height())),
                ("text", json!(text)),
            ] {
                fields.insert(name.into(), value);
            }
            return self.with(&fields).with_text(id, at, text, style, measure);
        }
        self.map(&ids, |element, fields| {
            fields.insert("text".into(), json!(text));
            fields.insert("originalText".into(), json!(text));
            resize_text(element, fields, text, None, None, &measure);
        })
    }

    pub fn text(&self, id: &str) -> Option<TextAt> {
        let element = self.element(id)?;
        let Shape::Text(text) = &element.shape else {
            return None;
        };
        Some(TextAt {
            text: match text.container_id {
                Some(_) => text.original().to_owned(),
                None => text.text.clone(),
            },
            at: (element.x, element.y),
            width: element.width,
            font: Font {
                family: font_family(text.font_family),
                size: text.font_size,
            },
            line_height: text.line_height,
            color: element.stroke_color.clone().unwrap_or_default(),
        })
    }

    /// What goes along with some elements: the rest of their groups, and the text inside of
    /// shapes.
    pub fn together(&self, ids: &HashSet<String>) -> HashSet<String> {
        let groups: HashSet<_> = self
            .elements()
            .filter(|element| ids.contains(&element.id))
            .filter_map(|element| outer_group(element))
            .collect();
        let has_group =
            |element: &Element| outer_group(element).is_some_and(|it| groups.contains(&it));
        let mut all: HashSet<String> = self
            .elements()
            .filter(|element| ids.contains(&element.id) || has_group(element))
            .map(|element| element.id.clone())
            .collect();
        let is_inside = |element: &Element| match &element.shape {
            Shape::Text(text) => text
                .container_id
                .as_ref()
                .is_some_and(|id| all.contains(id)),
            _ => false,
        };
        let inside: Vec<_> = self
            .elements()
            .filter(|element| is_inside(element))
            .map(|element| element.id.clone())
            .collect();
        all.extend(inside);
        all
    }

    /// What is on top at a point. A text inside of a shape stands for the shape.
    pub fn at(&self, point: Point, reach: f64) -> Option<&str> {
        let mut elements = self.elements().rev();
        let element = elements.find(|element| {
            !element.locked && !element.id.is_empty() && is_hit(element, point, reach)
        })?;
        match &element.shape {
            Shape::Text(text) => {
                let container = text.container_id.as_deref();
                let container = container.filter(|id| self.contains(id));
                Some(container.unwrap_or(&element.id))
            }
            _ => Some(&element.id),
        }
    }

    /// The text at a point, also inside of a shape.
    pub fn text_at(&self, point: Point, reach: f64) -> Option<&str> {
        let mut elements = self.elements().rev();
        let element = elements.find(|element| {
            let is_text = matches!(element.shape, Shape::Text(_));
            is_text && !element.locked && is_hit(element, point, reach)
        })?;
        Some(&element.id)
    }

    /// What is completely inside of an area.
    pub fn within(&self, [left, top, right, bottom]: Area) -> HashSet<String> {
        let is_inside = |element: &Element| {
            let mut corners = element.turned_corners().into_iter();
            corners.all(|(x, y)| x >= left && x <= right && y >= top && y <= bottom)
        };
        self.elements()
            .filter(|element| !element.locked && !element.id.is_empty() && is_inside(element))
            .map(|element| element.id.clone())
            .collect()
    }

    /// The ends and corners of a line, which can be moved on their own. An arrow with right angles
    /// has only its ends here, and [`parts`](Self::parts) for the rest.
    pub fn points(&self, id: &str) -> Option<Vec<Point>> {
        let element = self.element(id)?;
        let line = line(element)?;
        let points = shown_points(element);
        match points[..] {
            [first, .., last] if is_elbowed(line) => Some(vec![first, last]),
            _ => (points.len() > 1).then_some(points),
        }
    }

    pub fn is_line(&self, id: &str) -> bool {
        self.element(id)
            .is_some_and(|element| line(element).is_some())
    }

    /// Halfway along each part of a line, where it can get a new corner.
    pub fn middles(&self, id: &str) -> Vec<Point> {
        self.element(id)
            .map_or_else(Vec::new, |element| middles(element))
    }

    pub fn has_turned(&self, ids: &HashSet<String>) -> bool {
        self.elements()
            .any(|element| element.angle != 0. && ids.contains(&element.id))
    }

    pub fn moved(&self, ids: &HashSet<String>, (dx, dy): Point) -> Self {
        self.map(ids, |element, fields| {
            set(fields, "x", element.x + dx);
            set(fields, "y", element.y + dy);
            leave_bindings(element, fields, ids);
        })
        .with_ends(ids, |(x, y)| (x + dx, y + dy))
    }

    /// Moves an end or a corner of a line. An end leaves the shape where it was. A line that ends
    /// where it starts stays closed.
    pub fn with_point(&self, id: &str, index: usize, to: Point) -> Self {
        if self.has_right_angles(id) {
            return self.with_end(id, index == 0, to);
        }
        let moved = self.with_points(id, |points| {
            let last = points.len() - 1;
            let is_closed = last > 1 && points[0] == points[last];
            if is_closed && (index == 0 || index == last) {
                points[0] = to;
                points[last] = to;
            } else if let Some(point) = points.get_mut(index) {
                *point = to;
            }
        });
        let last = self.points(id).map_or(0, |points| points.len() - 1);
        moved.map(&HashSet::from([id.to_owned()]), |_, fields| {
            if index == 0 {
                unbind(fields, "startBinding");
            } else if index == last {
                unbind(fields, "endBinding");
            }
        })
    }

    /// Gives a line a new corner before one of its points.
    pub fn with_new_point(&self, id: &str, index: usize, at: Point) -> Self {
        self.with_points(id, |points| {
            if (1..points.len()).contains(&index) {
                points.insert(index, at);
            }
        })
    }

    /// Takes a corner out of a line. The ends stay.
    pub fn without_corner(&self, id: &str, at: Point) -> Self {
        self.with_points(id, |points| {
            let inner = 1..points.len() - 1;
            if let Some(index) = inner.into_iter().find(|index| points[*index] == at) {
                points.remove(index);
            }
        })
    }

    fn with_points(&self, id: &str, change: impl Fn(&mut Vec<Point>)) -> Self {
        let Some(before) = self.points(id).filter(|_| !self.has_right_angles(id)) else {
            return self.clone();
        };
        let mut points = before.clone();
        change(&mut points);
        if points == before {
            return self.clone();
        }
        self.map(&HashSet::from([id.to_owned()]), |element, fields| {
            // A line turns around its center, which has another place now.
            if element.angle != 0. {
                fields.insert("angle".into(), json!(0));
            }
            set_points(fields, &points);
        })
    }

    /// Makes what fills one area fill another.
    pub fn fitted(
        &self,
        ids: &HashSet<String>,
        from: Area,
        to: Area,
        measure: impl Fn(&str, &Font) -> f64,
    ) -> Self {
        let scale = |start: usize| {
            let (before, after) = (from[start + 2] - from[start], to[start + 2] - to[start]);
            if before.abs() < f64::EPSILON {
                1.
            } else {
                after.max(SMALLEST) / before
            }
        };
        let (wide, high) = (scale(0), scale(1));
        let place = |(x, y): Point| (to[0] + (x - from[0]) * wide, to[1] + (y - from[1]) * high);
        self.map(ids, |element, fields| {
            // What is turned keeps its angle, so that only its center takes a new place.
            let before = element.center();
            let center = place(before);
            let local = |(x, y): Point| {
                (
                    center.0 + (x - before.0) * wide,
                    center.1 + (y - before.1) * high,
                )
            };
            let (x, y) = local((element.x, element.y));
            match &element.shape {
                Shape::Text(text) if text.container_id.is_some() => {
                    let (width, height) = (element.width, element.height);
                    let (x, y) = place((element.x + width / 2., element.y + height / 2.));
                    set(fields, "x", x - width / 2.);
                    set(fields, "y", y - height / 2.);
                }
                Shape::Text(text) => {
                    set(fields, "x", x);
                    set(fields, "y", y);
                    let size = (text.font_size * high).max(SMALLEST);
                    resize_text(element, fields, &text.text, Some(size), None, &measure);
                }
                _ if !element.points().is_empty() => {
                    let points: Vec<_> = absolute(element).into_iter().map(local).collect();
                    set_points(fields, &points);
                }
                _ => {
                    set(fields, "x", x);
                    set(fields, "y", y);
                    set(fields, "width", element.width * wide);
                    set(fields, "height", element.height * high);
                }
            }
            leave_bindings(element, fields, ids);
        })
        .with_ends(ids, place)
    }

    /// Takes the ends of arrows along that are bound to what has moved.
    pub(crate) fn with_ends(&self, ids: &HashSet<String>, place: impl Fn(Point) -> Point) -> Self {
        let has_moved = |binding: &Value| bound_to(binding).is_some_and(|id| ids.contains(id));
        let arrows: HashSet<_> = self
            .elements()
            .filter(|element| !ids.contains(&element.id) && element.angle == 0.)
            .filter(|element| {
                line(element).is_some_and(|it| {
                    (has_moved(&it.start_binding) || has_moved(&it.end_binding))
                        && (!is_elbowed(it) || can_change(&absolute(element)))
                })
            })
            .map(|element| element.id.clone())
            .collect();
        if arrows.is_empty() {
            return self.clone();
        }
        self.map(&arrows, |element, fields| {
            let Some(line) = line(element) else {
                return;
            };
            let mut points = absolute(element);
            if let Some(first) = points.first_mut()
                && has_moved(&line.start_binding)
            {
                *first = place(*first);
            }
            if let Some(last) = points.last_mut()
                && has_moved(&line.end_binding)
            {
                *last = place(*last);
            }
            set_points(fields, &points);
        })
    }

    pub fn restyled(
        &self,
        ids: &HashSet<String>,
        change: &StyleChange,
        measure: impl Fn(&str, &Font) -> f64,
    ) -> Self {
        self.map(ids, |element, fields| {
            let is_text = matches!(element.shape, Shape::Text(_));
            let (name, value) = match change {
                StyleChange::Stroke(color) => ("strokeColor", json!(color)),
                StyleChange::Opacity(opacity) => ("opacity", short(*opacity)),
                StyleChange::FontSize(size) => {
                    if let Shape::Text(text) = &element.shape {
                        resize_text(element, fields, &text.text, Some(*size), None, &measure);
                    }
                    return;
                }
                StyleChange::Font(font) => {
                    if let Shape::Text(text) = &element.shape {
                        resize_text(element, fields, &text.text, None, Some(*font), &measure);
                    }
                    return;
                }
                StyleChange::Arrow(kind) => {
                    if matches!(element.shape, Shape::Arrow(_)) {
                        let is_curved = *kind == ArrowKind::Curved;
                        let corners = is_curved.then(|| json!({ "type": ROUND_LINE }));
                        fields.insert("roundness".into(), json!(corners));
                        set_elbowed(element, fields, *kind == ArrowKind::RightAngles);
                    }
                    return;
                }
                _ if is_text => return,
                StyleChange::Background(color) => ("backgroundColor", json!(color)),
                StyleChange::Fill(fill) => ("fillStyle", json!(fill)),
                StyleChange::StrokeWidth(width) => ("strokeWidth", json!(width)),
                StyleChange::StrokeStyle(style) => ("strokeStyle", json!(style)),
                StyleChange::Roughness(roughness) => ("roughness", short(*roughness)),
            };
            fields.insert(name.into(), value);
        })
    }

    /// Elements that are locked stay as they are until they are unlocked.
    pub fn locked(&self, ids: &HashSet<String>, is_locked: bool) -> Self {
        self.map(ids, |_, fields| {
            fields.insert("locked".into(), json!(is_locked));
        })
    }

    pub fn locked_ids(&self) -> HashSet<String> {
        self.elements()
            .filter(|element| element.locked && !element.id.is_empty())
            .map(|element| element.id.clone())
            .collect()
    }

    /// The locked element on top at a point.
    pub fn locked_at(&self, point: Point, reach: f64) -> Option<&str> {
        let mut elements = self.elements().rev();
        let element = elements.find(|element| {
            element.locked && !element.id.is_empty() && is_hit(element, point, reach)
        })?;
        Some(&element.id)
    }

    pub fn is_arrow(&self, id: &str) -> bool {
        self.element(id)
            .is_some_and(|element| matches!(element.shape, Shape::Arrow(_)))
    }

    pub fn is_picture(&self, id: &str) -> bool {
        self.element(id)
            .is_some_and(|element| matches!(element.shape, Shape::Image { .. }))
    }

    pub fn link(&self, id: &str) -> Option<&str> {
        self.element(id)?.link()
    }

    /// The elements with a link, with where it leads and the upper right corner.
    pub fn links(&self) -> impl Iterator<Item = (&str, &str, Point)> {
        self.elements().filter_map(|element| {
            let [_, corner, ..] = element.turned_corners();
            Some((element.id.as_str(), element.link()?, corner))
        })
    }

    /// Gives an element a link, or takes it away when there is no address.
    pub fn with_link(&self, id: &str, address: &str) -> Self {
        let address = Some(address.trim()).filter(|address| !address.is_empty());
        self.map(&HashSet::from([id.to_owned()]), |element, fields| {
            if element.link() != address {
                fields.insert("link".into(), json!(address));
            }
        })
    }

    /// How an element looks, for controls that show it.
    pub fn style(&self, id: &str) -> Option<Style> {
        let element = self.element(id)?;
        let color = |color: &Option<String>| color.clone().unwrap_or("transparent".into());
        Some(Style {
            stroke: color(&element.stroke_color),
            background: color(&element.background_color),
            fill: element.fill_style,
            stroke_width: element.stroke_width,
            stroke_style: element.stroke_style,
            roughness: element.roughness,
            opacity: element.opacity,
            font_size: match &element.shape {
                Shape::Text(text) => text.font_size,
                _ => Style::default().font_size,
            },
            font: match &element.shape {
                Shape::Text(text) => FontKind::of(text.font_family),
                _ => FontKind::default(),
            },
            arrow: match &element.shape {
                Shape::Arrow(line) if is_elbowed(line) => ArrowKind::RightAngles,
                Shape::Arrow(_) if !element.is_rounded() => ArrowKind::Straight,
                _ => ArrowKind::Curved,
            },
        })
    }
}

pub(crate) fn unbind(fields: &mut Fields, binding: &str) {
    if fields.contains_key(binding) {
        fields.insert(binding.into(), Value::Null);
    }
}

/// An arrow that moves away from a shape is not bound to it any more.
pub(crate) fn leave_bindings(element: &Element, fields: &mut Fields, moved: &HashSet<String>) {
    let Some(line) = line(element) else {
        return;
    };
    for (name, binding) in [
        ("startBinding", &line.start_binding),
        ("endBinding", &line.end_binding),
    ] {
        if bound_to(binding).is_some_and(|id| !moved.contains(id)) {
            unbind(fields, name);
        }
    }
}

/// Gives a text the size that its lines need. One inside of a shape stays around its center.
fn resize_text(
    element: &Element,
    fields: &mut Fields,
    lines: &str,
    size: Option<f64>,
    kind: Option<FontKind>,
    measure: &impl Fn(&str, &Font) -> f64,
) {
    let Shape::Text(text) = &element.shape else {
        return;
    };
    let font = Font {
        family: font_family(kind.map_or(text.font_family, FontKind::number)),
        size: size.unwrap_or(text.font_size),
    };
    let line_height = kind.map_or(text.line_height, FontKind::line_height);
    let widths = lines.split('\n').map(|line| measure(line, &font));
    let width = widths.fold(0., f64::max).max(SMALLEST);
    let height = lines.split('\n').count() as f64 * font.size * line_height;
    if size.is_some() {
        set(fields, "fontSize", font.size);
    }
    if let Some(kind) = kind {
        fields.insert("fontFamily".into(), json!(kind.number()));
        fields.insert("lineHeight".into(), json!(line_height));
    }
    if text.container_id.is_some() {
        set(fields, "x", element.x + (element.width - width) / 2.);
        set(fields, "y", element.y + (element.height - height) / 2.);
    }
    set(fields, "width", width);
    set(fields, "height", height);
}

pub(crate) fn outer_group(element: &Element) -> Option<String> {
    let groups = element.group_ids.as_array()?;
    Some(groups.last()?.as_str()?.to_owned())
}
