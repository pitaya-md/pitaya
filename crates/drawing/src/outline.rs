use crate::{
    elbow::is_elbowed,
    scene::{Element, Shape},
};
use std::f64::consts::{PI, TAU};

/// How far the corners of Excalidraw reach: a part of the shorter side, up to a length.
const CORNER_PART: f64 = 0.25;
const LARGEST_CORNER: f64 = 32.;
/// How far the ends of the handles of a quarter of a circle are from its ends.
const QUARTER: f64 = 0.552_284_75;
const PIECES_OF_CURVE: usize = 12;
/// How far the corners of an arrow with right angles reach.
const ELBOW: f64 = 16.;

pub(crate) type Point = (f64, f64);

#[derive(Clone, Copy, Debug)]
pub(crate) enum Segment {
    Line(Point),
    Curve(Point, Point, Point),
}

impl Segment {
    pub fn end(self) -> Point {
        match self {
            Self::Line(end) | Self::Curve(_, _, end) => end,
        }
    }
}

/// The edge of an element, in the coordinates of the scene.
#[derive(Clone, Debug)]
pub(crate) struct Outline {
    pub start: Point,
    pub segments: Vec<Segment>,
    pub is_closed: bool,
}

pub(crate) fn between(from: Point, to: Point, part: f64) -> Point {
    (
        from.0 + (to.0 - from.0) * part,
        from.1 + (to.1 - from.1) * part,
    )
}

fn distance(from: Point, to: Point) -> f64 {
    (to.0 - from.0).hypot(to.1 - from.1)
}

impl Outline {
    pub fn of(element: &Element) -> Option<Self> {
        let (x, y, width, height) = (element.x, element.y, element.width, element.height);
        let (right, bottom) = (x + width, y + height);
        let radius = |side: f64| {
            let radius = (side.abs() * CORNER_PART).min(LARGEST_CORNER);
            if element.is_rounded() { radius } else { 0. }
        };
        match &element.shape {
            Shape::Rectangle | Shape::Embeddable => {
                let corners = [(x, y), (right, y), (right, bottom), (x, bottom)];
                Some(Self::polygon(
                    &corners,
                    radius(width.abs().min(height.abs())),
                ))
            }
            Shape::Diamond => {
                let (middle, center) = (x + width / 2., y + height / 2.);
                let corners = [(middle, y), (right, center), (middle, bottom), (x, center)];
                let radius = distance(corners[0], corners[1]) * CORNER_PART;
                let radius = if element.is_rounded() { radius } else { 0. };
                Some(Self::rounded(&corners, radius, 1.))
            }
            Shape::Ellipse => Some(Self::ellipse(
                (x + width / 2., y + height / 2.),
                (width / 2., height / 2.),
            )),
            Shape::Line(line) | Shape::Arrow(line) => {
                let points: Vec<_> = line
                    .points
                    .iter()
                    .map(|(dx, dy)| (x + dx, y + dy))
                    .collect();
                if is_elbowed(line) {
                    return Self::elbowed(&points);
                }
                Self::line(&points, element.is_rounded())
            }
            Shape::Freedraw(stroke) => {
                let points: Vec<_> = stroke
                    .points
                    .iter()
                    .map(|(dx, dy)| (x + dx, y + dy))
                    .collect();
                Self::line(&points, true)
            }
            Shape::Text(_) | Shape::Image { .. } | Shape::Frame { .. } => None,
        }
    }

    pub fn polygon(corners: &[Point; 4], radius: f64) -> Self {
        Self::rounded(corners, radius, 2. / 3.)
    }

    /// A larger `pull` brings the curves closer to the corners.
    fn rounded(corners: &[Point; 4], radius: f64, pull: f64) -> Self {
        let part =
            |from: Point, to: Point| (radius / distance(from, to).max(f64::EPSILON)).min(0.5);
        let after = |index: usize| {
            let (corner, next) = (corners[index], corners[(index + 1) % 4]);
            between(corner, next, part(corner, next))
        };
        let mut segments = Vec::new();
        for index in 1..=4 {
            let (previous, corner) = (corners[index - 1], corners[index % 4]);
            let before = between(corner, previous, part(corner, previous));
            segments.push(Segment::Line(before));
            if radius > 0. {
                let end = after(index % 4);
                let handle = |from| between(from, corner, pull);
                segments.push(Segment::Curve(handle(before), handle(end), end));
            }
        }
        Self {
            start: after(0),
            segments,
            is_closed: true,
        }
    }

    pub fn ellipse(center: Point, radii: Point) -> Self {
        let at = |x: f64, y: f64| (center.0 + radii.0 * x, center.1 + radii.1 * y);
        let quarter = |turn: usize| {
            let angle = turn as f64 * PI / 2.;
            let (sin, cos) = (angle.sin().round(), angle.cos().round());
            Segment::Curve(
                at(cos - sin * QUARTER, sin + cos * QUARTER),
                at(cos * QUARTER - sin, sin * QUARTER + cos),
                at(-sin, cos),
            )
        };
        Self {
            start: at(1., 0.),
            segments: (0..4).map(quarter).collect(),
            is_closed: true,
        }
    }

    /// A line through all points. A smooth one runs through each point in the direction from the
    /// one before to the one after.
    pub fn line(points: &[Point], is_smooth: bool) -> Option<Self> {
        let (start, last) = (*points.first()?, *points.last()?);
        let at = |index: isize| points[usize::try_from(index).unwrap_or(0).min(points.len() - 1)];
        let segments = (1..points.len()).map(|index| {
            let end = points[index];
            if !is_smooth || points.len() < 3 {
                return Segment::Line(end);
            }
            let index = index as isize;
            let (before, from, after) = (at(index - 2), at(index - 1), at(index + 1));
            let first = (
                from.0 + (end.0 - before.0) / 6.,
                from.1 + (end.1 - before.1) / 6.,
            );
            let second = (
                end.0 - (after.0 - from.0) / 6.,
                end.1 - (after.1 - from.1) / 6.,
            );
            Segment::Curve(first, second, end)
        });
        Some(Self {
            start,
            segments: segments.collect(),
            is_closed: points.len() > 3 && distance(start, last) < 1.,
        })
    }

    /// Straight parts with round corners between them.
    fn elbowed(points: &[Point]) -> Option<Self> {
        let (start, last) = (*points.first()?, *points.last()?);
        let mut segments = Vec::new();
        for corner in points.windows(3) {
            let [from, at, to] = [corner[0], corner[1], corner[2]];
            let (before, after) = (distance(at, from), distance(at, to));
            let reach = ELBOW.min(before / 2.).min(after / 2.);
            let part = |length: f64| reach / length.max(f64::EPSILON);
            let (enter, leave) = (
                between(at, from, part(before)),
                between(at, to, part(after)),
            );
            segments.push(Segment::Line(enter));
            segments.push(Segment::Curve(
                between(enter, at, 2. / 3.),
                between(leave, at, 2. / 3.),
                leave,
            ));
        }
        segments.push(Segment::Line(last));
        Some(Self {
            start,
            segments,
            is_closed: false,
        })
    }

    /// The outline as straight pieces that are short enough to look round.
    pub fn corners(&self) -> Vec<Point> {
        let mut corners = vec![self.start];
        let mut from = self.start;
        for segment in &self.segments {
            match *segment {
                Segment::Line(end) => corners.push(end),
                Segment::Curve(first, second, end) => {
                    corners.extend((1..=PIECES_OF_CURVE).map(|step| {
                        let part = step as f64 / PIECES_OF_CURVE as f64;
                        let (a, b) = (between(from, first, part), between(first, second, part));
                        let c = between(second, end, part);
                        between(between(a, b, part), between(b, c, part), part)
                    }));
                }
            }
            from = segment.end();
        }
        corners
    }

    /// The end of the line and the direction in which it gets there.
    pub fn tip(&self, is_start: bool) -> Option<(Point, f64)> {
        let mut corners = self.corners();
        if is_start {
            corners.reverse();
        }
        let tip = *corners.last()?;
        let from = corners
            .iter()
            .rev()
            .find(|from| distance(**from, tip) > 1.)?;
        Some((tip, (tip.1 - from.1).atan2(tip.0 - from.0)))
    }

    /// The place halfway along one segment.
    pub fn middle_of(&self, segment: usize) -> Option<Point> {
        let start = match segment.checked_sub(1) {
            Some(before) => self.segments.get(before)?.end(),
            None => self.start,
        };
        let part = Self {
            start,
            segments: vec![*self.segments.get(segment)?],
            is_closed: false,
        };
        let mut left = part.length() / 2.;
        let corners = part.corners();
        for pair in corners.windows(2) {
            let length = distance(pair[0], pair[1]);
            if length >= left {
                return Some(between(pair[0], pair[1], left / length.max(f64::EPSILON)));
            }
            left -= length;
        }
        corners.last().copied()
    }

    pub fn length(&self) -> f64 {
        let corners = self.corners();
        corners
            .windows(2)
            .map(|pair| distance(pair[0], pair[1]))
            .sum()
    }
}

/// The place at a distance and an angle from another.
pub(crate) fn toward(from: Point, angle: f64, distance: f64) -> Point {
    (
        from.0 + angle.cos() * distance,
        from.1 + angle.sin() * distance,
    )
}

/// Parallel lines that fill a shape, in one direction. They use up some of the room, which one
/// drawing shares. `None` when the room is not enough.
pub(crate) fn hatch(
    corners: &[Point],
    angle: f64,
    gap: f64,
    room: &mut usize,
) -> Option<Vec<(Point, Point)>> {
    const MOST_LINES: f64 = 2000.;
    /// Looking at this many corners takes about as long as drawing one line.
    const CORNERS_PER_LINE: usize = 256;
    let turned = |point: Point, angle: f64| {
        let (sin, cos) = (angle % TAU).sin_cos();
        (point.0 * cos - point.1 * sin, point.0 * sin + point.1 * cos)
    };
    let level: Vec<_> = corners
        .iter()
        .map(|corner| turned(*corner, -angle))
        .collect();
    let top = level.iter().map(|corner| corner.1).fold(f64::MAX, f64::min);
    let bottom = level.iter().map(|corner| corner.1).fold(f64::MIN, f64::max);
    let gap = gap.max((bottom - top) / MOST_LINES).max(0.1);
    let mut lines = Vec::new();
    let mut y = top + gap / 2.;
    while y < bottom {
        let edges = level.iter().zip(level.iter().cycle().skip(1));
        let mut crossings: Vec<_> = edges
            .filter(|(from, to)| (from.1 <= y) != (to.1 <= y))
            .map(|(from, to)| from.0 + (y - from.1) / (to.1 - from.1) * (to.0 - from.0))
            .collect();
        let used = 1 + corners.len() / CORNERS_PER_LINE + crossings.len() / 2;
        let Some(left) = room.checked_sub(used) else {
            *room = 0;
            return None;
        };
        *room = left;
        crossings.sort_by(f64::total_cmp);
        for pair in crossings.as_chunks::<2>().0 {
            lines.push((turned((pair[0], y), angle), turned((pair[1], y), angle)));
        }
        y += gap;
    }
    Some(lines)
}
