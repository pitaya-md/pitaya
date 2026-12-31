//! The way between two points that has only right angles, few corners, and goes around the shapes at
//! its ends.

use std::{cmp::Reverse, collections::BinaryHeap};

use super::is_level;
use crate::{change::Area, outline::Point};

/// How far a way stays from the shapes at its ends when there is room.
const ROOM: f64 = 40.;
/// A shorter part between two others is none.
pub(super) const SHORTEST: f64 = 1.;
const NOTHING: f64 = 0.005;
/// The search has a place for each pair of points, so a longer way would stop the board.
const MOST_POINTS: usize = 50;
const FARTHEST: f64 = 1e9;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Heading {
    Up,
    Right,
    Down,
    Left,
}

impl Heading {
    const ALL: [Self; 4] = [Self::Up, Self::Right, Self::Down, Self::Left];

    pub fn along((x, y): Point) -> Self {
        match (x.abs() > y.abs(), x > 0., y > 0.) {
            (true, true, _) => Self::Right,
            (true, false, _) => Self::Left,
            (false, _, true) => Self::Down,
            (false, _, false) => Self::Up,
        }
    }

    pub fn vector(self) -> Point {
        match self {
            Self::Up => (0., -1.),
            Self::Right => (1., 0.),
            Self::Down => (0., 1.),
            Self::Left => (-1., 0.),
        }
    }

    fn is_across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    fn back(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Right => Self::Left,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct End {
    pub at: Point,
    /// The direction in which an arrow leaves here.
    pub heading: Option<Heading>,
    pub shape: Option<Area>,
}

impl End {
    pub fn free(at: Point) -> Self {
        Self {
            at,
            heading: None,
            shape: None,
        }
    }

    fn toward(self, other: Point) -> Self {
        let by = (other.0 - self.at.0, other.1 - self.at.1);
        Self {
            heading: self.heading.or(Some(Heading::along(by))),
            ..self
        }
    }

    fn area(&self) -> Area {
        let (x, y) = self.at;
        self.shape.unwrap_or([x, y, x, y])
    }
}

#[derive(Clone, Copy)]
enum Goal {
    End(End),
    /// A place that the way runs through, across or down.
    Through(Point, bool),
}

pub(super) fn middle(from: Point, to: Point) -> Point {
    ((from.0 + to.0) / 2., (from.1 + to.1) / 2.)
}

fn is_across(from: Point, to: Point) -> bool {
    (to.0 - from.0).abs() >= (to.1 - from.1).abs()
}

fn is_same(from: Point, to: Point) -> bool {
    (from.0 - to.0).abs() < NOTHING && (from.1 - to.1).abs() < NOTHING
}

fn is_near((x, y): Point) -> bool {
    x.abs() < FARTHEST && y.abs() < FARTHEST
}

pub(crate) fn can_change(points: &[Point]) -> bool {
    points.len() <= MOST_POINTS && points.iter().copied().all(is_near)
}

#[derive(Clone, Debug)]
pub(super) struct Path {
    pub points: Vec<Point>,
    /// For each part between two points.
    pub is_fixed: Vec<bool>,
}

impl Path {
    pub fn is_square(&self) -> bool {
        let is_level = |part: &[Point]| is_level(part[0], part[1]);
        let turns = |part: &[Point]| is_across(part[0], part[1]) != is_across(part[1], part[2]);
        self.points.windows(2).all(is_level) && self.points.windows(3).all(turns)
    }

    pub fn move_part(&mut self, index: usize, to: Point) {
        let Some([from, end]) = self.points.get_mut(index..index + 2) else {
            return;
        };
        if is_across(*from, *end) {
            (from.1, end.1) = (to.1, to.1);
        } else {
            (from.0, end.0) = (to.0, to.0);
        }
        self.is_fixed[index] = true;
    }

    /// The way between other ends. The parts that are fixed stay. There is none for a path that
    /// nobody would draw, with too many points or too large.
    pub fn between(&self, from: End, to: End) -> Option<Self> {
        let ends = [from, to].into_iter().flat_map(|end| {
            let [left, top, right, bottom] = end.area();
            [end.at, (left, top), (right, bottom)]
        });
        if !can_change(&self.points) || !ends.into_iter().all(is_near) {
            return None;
        }
        Some(self.way_between(from, to))
    }

    fn way_between(&self, from: End, to: End) -> Self {
        let first = self.is_fixed.iter().position(|is_fixed| *is_fixed);
        let last = self.is_fixed.iter().rposition(|is_fixed| *is_fixed);
        let Some((first, last)) = first.zip(last) else {
            let (from, to) = (from.toward(to.at), to.toward(from.at));
            let points = way(from, Goal::End(to), &[]);
            let is_fixed = vec![false; points.len() - 1];
            return Self { points, is_fixed }.tidy();
        };
        let part = |index: usize| {
            let (from, to) = (self.points[index], self.points[index + 1]);
            Goal::Through(middle(from, to), is_across(from, to))
        };
        let mut points = way(from, part(first), &self.points);
        let mut is_fixed = vec![false; points.len() - 1];
        if let Some(into_first) = is_fixed.last_mut() {
            *into_first = true;
        }
        for index in first + 1..=last {
            points.push(self.points[index]);
            is_fixed.push(self.is_fixed[index - 1]);
        }
        let mut rest = way(to, part(last), &self.points);
        rest.reverse();
        is_fixed.push(true);
        is_fixed.extend((1..rest.len()).map(|index| index == 1));
        points.extend(rest);
        Self { points, is_fixed }.tidy()
    }

    /// Leaves out corners at which nothing turns, and parts that are too short to see.
    fn tidy(mut self) -> Self {
        loop {
            let points = &self.points;
            let straight = (1..points.len() - 1).find(|corner| {
                let (before, at, after) = (points[corner - 1], points[*corner], points[corner + 1]);
                is_same(before, at)
                    || is_same(at, after)
                    || is_across(before, at) == is_across(at, after)
            });
            if let Some(corner) = straight {
                self.points.remove(corner);
                let is_fixed = self.is_fixed.remove(corner);
                self.is_fixed[corner - 1] |= is_fixed;
                continue;
            }
            let short = (1..points.len().saturating_sub(2)).find(|start| {
                let (from, to) = (points[*start], points[start + 1]);
                (from.0 - to.0).abs() + (from.1 - to.1).abs() < SHORTEST
            });
            let Some(start) = short else {
                break;
            };
            self.leave_out(start);
        }
        let last = self.is_fixed.len() - 1;
        for end in [0, last] {
            self.is_fixed[end] = false;
        }
        self
    }

    /// Makes one part of those before and after a short one.
    fn leave_out(&mut self, start: usize) {
        let (before, after) = (self.points[start - 1], self.points[start + 2]);
        let is_across = is_across(before, self.points[start]);
        let is_end = [start == 1, start + 3 == self.points.len()];
        let keeps_before = is_end[0] || !is_end[1] && self.is_fixed[start - 1];
        if is_end != [true, true] {
            let (moved, by) = match keeps_before {
                true => (start + 2, before),
                false => (start - 1, after),
            };
            if is_across {
                self.points[moved].1 = by.1;
            } else {
                self.points[moved].0 = by.0;
            }
        }
        self.is_fixed[start - 1] |= self.is_fixed[start + 1];
        self.points.drain(start..start + 2);
        self.is_fixed.drain(start..start + 2);
    }
}

/// A shape with the room around it. Two shapes that are near share the room between them.
fn with_room(shape: Area, other: Area) -> Area {
    let room = |gap: f64| if gap >= 0. { ROOM.min(gap / 2.) } else { ROOM };
    [
        shape[0] - room(shape[0] - other[2]),
        shape[1] - room(shape[1] - other[3]),
        shape[2] + room(other[0] - shape[2]),
        shape[3] + room(other[1] - shape[3]),
    ]
}

fn has_inside([left, top, right, bottom]: Area, (x, y): Point) -> bool {
    x > left + NOTHING && x < right - NOTHING && y > top + NOTHING && y < bottom - NOTHING
}

/// Where the way may turn for the first time.
fn first_turn(end: &End, room: Area) -> Point {
    let (x, y) = end.at;
    match end.heading.filter(|_| end.shape.is_some()) {
        Some(Heading::Up) => (x, y.min(room[1])),
        Some(Heading::Right) => (x.max(room[2]), y),
        Some(Heading::Down) => (x, y.max(room[3])),
        Some(Heading::Left) => (x.min(room[0]), y),
        None => end.at,
    }
}

/// Between two shapes that are apart, and otherwise between two points.
fn halfway(one: (f64, f64), other: (f64, f64), points: (f64, f64)) -> f64 {
    if one.1 <= other.0 {
        (one.1 + other.0) / 2.
    } else if other.1 <= one.0 {
        (other.1 + one.0) / 2.
    } else {
        (points.0 + points.1) / 2.
    }
}

/// Fewer corners win over a shorter way, and that wins over corners in better places.
type Cost = (u32, i64, u32);

fn way(from: End, goal: Goal, known: &[Point]) -> Vec<Point> {
    let (to, area) = match &goal {
        Goal::End(end) => (end.at, end.area()),
        Goal::Through(place, _) => (*place, [place.0, place.1, place.0, place.1]),
    };
    let rooms = (with_room(from.area(), area), with_room(area, from.area()));
    let start = first_turn(&from, rooms.0);
    let last = match &goal {
        Goal::End(end) => first_turn(end, rooms.1),
        Goal::Through(place, _) => *place,
    };
    let mut obstacles = Vec::new();
    for (shape, room, others) in [
        (from.shape, rooms.0, [to, last]),
        (goal.shape(), rooms.1, [from.at, start]),
    ] {
        let is_clear = |area: &Area| !others.iter().any(|other| has_inside(*area, *other));
        obstacles.extend(shape.and_then(|shape| [room, shape].into_iter().find(is_clear)));
    }
    let halfway = (
        halfway(
            (from.area()[0], from.area()[2]),
            (area[0], area[2]),
            (start.0, last.0),
        ),
        halfway(
            (from.area()[1], from.area()[3]),
            (area[1], area[3]),
            (start.1, last.1),
        ),
    );
    let mut good = vec![halfway];
    good.extend(known);
    let sides = obstacles
        .iter()
        .flat_map(|[left, top, right, bottom]| [(*left, *top), (*right, *bottom)]);
    let mut places: Vec<_> = good.iter().copied().chain([start, last]).collect();
    places.extend(sides);
    let search = Search {
        columns: lines(places.iter().map(|place| place.0)),
        rows: lines(places.iter().map(|place| place.1)),
        good,
        obstacles: &obstacles,
        heading: from.heading,
        goal,
    };
    let turns = search.run(start, last).or_else(|| {
        let search = Search {
            obstacles: &[],
            ..search
        };
        search.run(start, last)
    });
    let turns = turns.unwrap_or_else(|| vec![start, (last.0, start.1), last]);
    let mut points = vec![from.at];
    points.extend(turns);
    points.push(to);
    points.dedup_by(|one, other| is_same(*one, *other));
    if points.len() == 1 {
        points.push(to);
    }
    points
}

impl Goal {
    fn shape(&self) -> Option<Area> {
        match self {
            Self::End(end) => end.shape,
            Self::Through(..) => None,
        }
    }
}

fn lines(places: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut lines: Vec<_> = places.collect();
    lines.sort_by(f64::total_cmp);
    lines.dedup_by(|one, other| (*one - *other).abs() < NOTHING);
    lines
}

fn index_in(lines: &[f64], place: f64) -> Option<usize> {
    lines.iter().position(|line| (line - place).abs() < NOTHING)
}

/// Looks for the best way along the lines at which it could turn.
struct Search<'a> {
    columns: Vec<f64>,
    rows: Vec<f64>,
    good: Vec<Point>,
    obstacles: &'a [Area],
    heading: Option<Heading>,
    goal: Goal,
}

impl Search<'_> {
    /// One for each direction in which the way gets to a place, and one for a way that has not begun.
    const DIRECTIONS: usize = 5;

    fn place(&self, state: usize) -> Point {
        let place = state / Self::DIRECTIONS;
        let wide = self.columns.len();
        (self.columns[place % wide], self.rows[place / wide])
    }

    fn state(&self, place: Point, direction: usize) -> Option<usize> {
        let column = index_in(&self.columns, place.0)?;
        let row = index_in(&self.rows, place.1)?;
        Some((row * self.columns.len() + column) * Self::DIRECTIONS + direction)
    }

    fn next(&self, state: usize, heading: Heading) -> Option<usize> {
        let place = state / Self::DIRECTIONS;
        let wide = self.columns.len();
        let (column, row) = (place % wide, place / wide);
        let next = match heading {
            Heading::Up => row.checked_sub(1)? * wide + column,
            Heading::Down if row + 1 < self.rows.len() => place + wide,
            Heading::Left => row * wide + column.checked_sub(1)?,
            Heading::Right if column + 1 < wide => place + 1,
            Heading::Down | Heading::Right => return None,
        };
        Some(next * Self::DIRECTIONS + heading as usize)
    }

    /// How many corners a way needs that gets to the goal in a direction.
    fn turns_at_goal(&self, heading: Option<Heading>) -> Option<u32> {
        match (self.goal, heading) {
            (Goal::Through(_, is_across), Some(heading)) => {
                (heading.is_across() == is_across).then_some(0)
            }
            (Goal::Through(..), None) => None,
            (Goal::End(End { heading: None, .. }), _) | (_, None) => Some(0),
            (
                Goal::End(End {
                    heading: Some(out), ..
                }),
                Some(heading),
            ) => (heading != out).then_some(u32::from(heading != out.back())),
        }
    }

    fn run(&self, start: Point, goal: Point) -> Option<Vec<Point>> {
        let begins = self.heading.map_or(4, |heading| heading as usize);
        let start = self.state(start, begins)?;
        let goal = self.state(goal, 0)? / Self::DIRECTIONS;
        let done = self.columns.len() * self.rows.len() * Self::DIRECTIONS;
        let mut best: Vec<Option<(Cost, usize)>> = vec![None; done + 1];
        let mut open = BinaryHeap::from([Reverse(((0, 0, 0), start))]);
        best[start] = Some(((0, 0, 0), start));
        while let Some(Reverse((cost, state))) = open.pop() {
            if state == done {
                break;
            }
            if best[state].is_some_and(|(known, _)| known < cost) {
                continue;
            }
            let mut go = |next: usize, cost: Cost| {
                if best[next].is_none_or(|(known, _)| cost < known) {
                    best[next] = Some((cost, state));
                    open.push(Reverse((cost, next)));
                }
            };
            let from = self.place(state);
            let before = Heading::ALL.get(state % Self::DIRECTIONS).copied();
            if state / Self::DIRECTIONS == goal
                && let Some(turns) = self.turns_at_goal(before)
            {
                go(done, (cost.0 + turns, cost.1, cost.2 + turns));
            }
            for heading in Heading::ALL {
                let is_back = before == Some(heading.back());
                let Some(next) = self.next(state, heading).filter(|_| !is_back) else {
                    continue;
                };
                let to = self.place(next);
                let between = middle(from, to);
                if self.obstacles.iter().any(|area| has_inside(*area, between)) {
                    continue;
                }
                let turns = before.is_some_and(|before| before != heading);
                let is_good = self.good.iter().any(|good| {
                    let by = if heading.is_across() {
                        good.1 - from.1
                    } else {
                        good.0 - from.0
                    };
                    by.abs() < NOTHING
                });
                let length = (to.0 - from.0).abs() + (to.1 - from.1).abs();
                go(
                    next,
                    (
                        cost.0 + u32::from(turns),
                        cost.1.saturating_add((length * 100.).round() as i64),
                        cost.2 + u32::from(turns && !is_good),
                    ),
                );
            }
        }
        let mut state = best[done]?.1;
        let mut points = vec![self.place(state)];
        while state != start {
            state = best[state]?.1;
            points.push(self.place(state));
        }
        points.reverse();
        Some(points)
    }
}
