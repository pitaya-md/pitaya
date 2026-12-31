use crate::outline::{Outline, Point, Segment, between};
use std::fmt::Write;

/// How far a point may be from where it belongs, for a roughness of one.
const REACH: f64 = 2.;
/// Long lines would look shaky with the same waves as short ones.
const LONGEST_ROUGH: f64 = 200.;

/// Draws outlines as a hand would. The same seed always gives the same lines.
pub(crate) struct Pen {
    state: u32,
    roughness: f64,
    /// Solid lines are drawn twice. Dashes would fill the gaps of each other.
    strokes: usize,
}

impl Pen {
    pub fn new(seed: i64, roughness: f64, is_solid: bool) -> Self {
        let roughness = roughness.clamp(0., 5.);
        Self {
            state: (seed as u32) | 1,
            roughness,
            strokes: if is_solid && roughness > 0. { 2 } else { 1 },
        }
    }

    fn random(&mut self) -> f64 {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 17;
        self.state ^= self.state << 5;
        f64::from(self.state) / f64::from(u32::MAX) * 2. - 1.
    }

    fn near(&mut self, point: Point, reach: f64) -> Point {
        let reach = reach * self.roughness;
        (
            point.0 + self.random() * reach,
            point.1 + self.random() * reach,
        )
    }

    /// The path data of the outline.
    pub fn draw(&mut self, outline: &Outline) -> String {
        let mut path = String::new();
        if self.roughness == 0. {
            exact(&mut path, outline);
            return path;
        }
        for _ in 0..self.strokes {
            let mut from = outline.start;
            move_to(&mut path, from);
            for segment in &outline.segments {
                let end = segment.end();
                let length = (end.0 - from.0).hypot(end.1 - from.1);
                let calm = (LONGEST_ROUGH / length.max(1.)).min(1.).sqrt();
                let reach = (REACH * calm).min(length / 10.);
                let (first, second) = match *segment {
                    Segment::Line(end) => (between(from, end, 0.3), between(from, end, 0.7)),
                    Segment::Curve(first, second, _) => (first, second),
                };
                let (first, second) = (self.near(first, reach), self.near(second, reach));
                curve_to(&mut path, first, second, self.near(end, reach / 4.));
                from = end;
            }
        }
        path
    }

    pub fn line(&mut self, from: Point, to: Point) -> String {
        self.draw(&Outline {
            start: from,
            segments: vec![Segment::Line(to)],
            is_closed: false,
        })
    }
}

pub(crate) fn exact(path: &mut String, outline: &Outline) {
    move_to(path, outline.start);
    for segment in &outline.segments {
        match *segment {
            Segment::Line(end) => push(path, 'L', &[end]),
            Segment::Curve(first, second, end) => curve_to(path, first, second, end),
        }
    }
    if outline.is_closed {
        path.push('Z');
    }
}

fn move_to(path: &mut String, point: Point) {
    push(path, 'M', &[point]);
}

fn curve_to(path: &mut String, first: Point, second: Point, end: Point) {
    push(path, 'C', &[first, second, end]);
}

fn push(path: &mut String, command: char, points: &[Point]) {
    path.push(command);
    for (x, y) in points {
        // Writing to a string cannot fail.
        let _ = write!(path, "{x:.2} {y:.2} ");
    }
}
