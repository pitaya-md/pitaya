//! The repulsion between many points in less time than one look at each pair takes, as Barnes and
//! Hut do it: points that are far away together count as one.

use crate::Place;

/// How wide a square may look, for its distance, to count as one point.
const WIDEST: f32 = 0.9;
const MOST_IN_LEAF: usize = 8;
/// Each level takes two bits of a code.
const LEVELS: u32 = 16;

#[derive(Clone, Copy, Debug)]
struct Square {
    middle: Place,
    width: f32,
    /// The points in it.
    start: u32,
    end: u32,
    /// The square to go on with after this one and all in it.
    next: u32,
    is_leaf: bool,
}

/// Points in the order of a curve that keeps neighbors together, and the squares around them, each
/// before those in it.
#[derive(Clone, Debug, Default)]
pub(crate) struct QuadTree {
    codes: Vec<(u32, u32)>,
    points: Vec<Place>,
    squares: Vec<Square>,
}

impl QuadTree {
    pub fn fill(&mut self, places: &[Place]) {
        self.codes.clear();
        self.points.clear();
        self.squares.clear();
        let Some(first) = places.first() else {
            return;
        };
        let (mut low, mut high) = (*first, *first);
        for place in places {
            low = Place::new(low.x.min(place.x), low.y.min(place.y));
            high = Place::new(high.x.max(place.x), high.y.max(place.y));
        }
        let width = (high.x - low.x).max(high.y - low.y).max(1.);
        let cells = (1u32 << LEVELS) as f32;
        let cell = |length: f32| (length / width * cells).min(cells - 1.) as u32;
        let codes = places.iter().zip(0..).map(|(place, index)| {
            let code = spread(cell(place.x - low.x)) | spread(cell(place.y - low.y)) << 1;
            (code, index)
        });
        self.codes.extend(codes);
        self.codes.sort_unstable();
        let points = self.codes.iter().map(|(_, index)| places[*index as usize]);
        self.points.extend(points);
        self.divide(0, places.len(), 0, width);
    }

    fn divide(&mut self, start: usize, end: usize, level: u32, width: f32) -> Place {
        let square = self.squares.len();
        let is_leaf = end - start <= MOST_IN_LEAF || level == LEVELS;
        self.squares.push(Square {
            middle: Place::default(),
            width,
            start: start as u32,
            end: end as u32,
            next: 0,
            is_leaf,
        });
        let mut sum = Place::default();
        if is_leaf {
            for point in &self.points[start..end] {
                sum += *point;
            }
        } else {
            let shift = 2 * (LEVELS - 1 - level);
            let mut from = start;
            for quarter in 0..4 {
                let codes = &self.codes[from..end];
                let count = codes.partition_point(|(code, _)| code >> shift & 3 <= quarter);
                if count > 0 {
                    sum += self.divide(from, from + count, level + 1, width / 2.);
                    from += count;
                }
            }
        }
        self.squares[square].middle = sum * (1. / (end - start) as f32);
        self.squares[square].next = self.squares.len() as u32;
        sum
    }

    /// The place of each point of [`fill`](Self::fill), in the order of this tree. Points that
    /// follow each other are near, so their pushes are found faster together.
    pub fn order(&self) -> impl ExactSizeIterator<Item = usize> {
        self.codes.iter().map(|(_, index)| *index as usize)
    }

    /// How the other points push the one that is `at` in the [`order`](Self::order), when each
    /// pushes with one divided by the distance.
    pub fn push(&self, at: usize) -> Place {
        let place = self.points[at];
        let mut push = Place::default();
        let mut next = 0;
        while let Some(square) = self.squares.get(next) {
            let (start, end) = (square.start as usize, square.end as usize);
            let away = place - square.middle;
            let distance = away.squared();
            let is_far = square.width * square.width < WIDEST * WIDEST * distance;
            if is_far && !(start..end).contains(&at) {
                push += away * ((end - start) as f32 / distance);
                next = square.next as usize;
                continue;
            }
            if square.is_leaf {
                for (other, point) in (start..).zip(&self.points[start..end]) {
                    if other != at {
                        push += push_of(place - *point, at, other);
                    }
                }
                next = square.next as usize;
            } else {
                next += 1;
            }
        }
        push
    }
}

/// Points at the same place need some way to part, and it has to be another one for each.
fn push_of(away: Place, at: usize, other: usize) -> Place {
    let distance = away.squared();
    if distance > 1e-6 {
        return away * (1. / distance.max(1.));
    }
    let angle = (at.min(other) as f32 * 2.4 + at.max(other) as f32) % std::f32::consts::TAU;
    let away = Place::new(angle.cos(), angle.sin());
    match at < other {
        true => away,
        false => away * -1.,
    }
}

/// Puts a zero before each of the lowest 16 bits.
fn spread(mut bits: u32) -> u32 {
    bits = (bits | bits << 8) & 0x00ff_00ff;
    bits = (bits | bits << 4) & 0x0f0f_0f0f;
    bits = (bits | bits << 2) & 0x3333_3333;
    (bits | bits << 1) & 0x5555_5555
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_push_is_close_to_that_of_each_pair() {
        let spot = |index: usize| {
            let angle = index as f32 * 2.4;
            let length = (index as f32).sqrt() * 20.;
            Place::new(angle.cos() * length + 300., angle.sin() * length)
        };
        let mut places: Vec<_> = (0..2_000).map(spot).collect();
        places.extend([Place::new(9_000., 9_000.); 40]);
        let mut tree = QuadTree::default();
        tree.fill(&places);
        for (at, index) in tree.order().enumerate() {
            let others = tree.order().enumerate().filter(|(other, _)| *other != at);
            let mut exact = Place::default();
            for (other, place) in others {
                exact += push_of(places[index] - places[place], at, other);
            }
            let error = (tree.push(at) - exact).squared().sqrt();
            assert!(error < 1.5, "{error} at {index}");
        }
    }
}
