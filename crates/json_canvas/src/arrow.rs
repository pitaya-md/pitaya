use crate::{Area, Side};

pub type Place = (f64, f64);

/// How far a curve goes straight on from a side before it turns, at least and at most.
const LEAST_REACH: f64 = 25.;
const MOST_REACH: f64 = 400.;

/// The cubic curve between two nodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrow {
    pub from: Place,
    pub controls: [Place; 2],
    pub to: Place,
}

impl Side {
    pub const ALL: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    /// Away from the node.
    fn direction(self) -> Place {
        match self {
            Self::Top => (0., -1.),
            Self::Right => (1., 0.),
            Self::Bottom => (0., 1.),
            Self::Left => (-1., 0.),
        }
    }

    /// The middle of this side.
    pub fn of(self, area: &Area) -> Place {
        let (across, down) = self.direction();
        (
            area.x + area.width * (1. + across) / 2.,
            area.y + area.height * (1. + down) / 2.,
        )
    }
}

impl Arrow {
    pub(crate) fn between(from: (&Area, Option<Side>), to: (&Area, Option<Side>)) -> Self {
        let (from_side, to_side) = nearest(from, to);
        let (start, end) = (from_side.of(from.0), to_side.of(to.0));
        let reach = (away(start, end) / 2.).clamp(LEAST_REACH, MOST_REACH);
        let control = |(x, y): Place, side: Side| {
            let (across, down) = side.direction();
            (x + across * reach, y + down * reach)
        };
        Self {
            from: start,
            controls: [control(start, from_side), control(end, to_side)],
            to: end,
        }
    }

    /// From a side of a node to a place that is no node yet.
    pub fn leading_to(to: Place, from: &Area, side: Side) -> Self {
        let start = side.of(from);
        let reach = (away(start, to) / 2.).clamp(LEAST_REACH, MOST_REACH);
        let (across, down) = side.direction();
        let one = (start.0 + across * reach, start.1 + down * reach);
        Self {
            from: start,
            controls: [one, (one.0.midpoint(to.0), one.1.midpoint(to.1))],
            to,
        }
    }

    /// The place at a part of the way, from 0 to 1.
    pub fn at(&self, part: f64) -> Place {
        let rest = 1. - part;
        let [one, two] = self.controls;
        let weights = [
            (self.from, rest.powi(3)),
            (one, 3. * rest * rest * part),
            (two, 3. * rest * part * part),
            (self.to, part.powi(3)),
        ];
        weights.iter().fold((0., 0.), |sum, ((x, y), weight)| {
            (sum.0 + x * weight, sum.1 + y * weight)
        })
    }

    /// The left, top, right and bottom of an area that the whole curve is in.
    pub fn bounds(&self) -> [f64; 4] {
        let places = [self.from, self.controls[0], self.controls[1], self.to];
        places.iter().fold(
            [f64::MAX, f64::MAX, f64::MIN, f64::MIN],
            |[left, top, right, bottom], (x, y)| {
                [left.min(*x), top.min(*y), right.max(*x), bottom.max(*y)]
            },
        )
    }
}

fn away(one: Place, other: Place) -> f64 {
    (one.0 - other.0).hypot(one.1 - other.1)
}

/// The sides that are closest to each other, among those that the file leaves open.
fn nearest(from: (&Area, Option<Side>), to: (&Area, Option<Side>)) -> (Side, Side) {
    if let (Some(from), Some(to)) = (from.1, to.1) {
        return (from, to);
    }
    let sides = |side: Option<Side>| {
        let all = Side::ALL.into_iter();
        all.filter(move |one| side.is_none_or(|side| side == *one))
    };
    let pairs = sides(from.1).flat_map(|one| sides(to.1).map(move |other| (one, other)));
    let length = |(one, other): &(Side, Side)| away(one.of(from.0), other.of(to.0));
    pairs
        .min_by(|a, b| length(a).total_cmp(&length(b)))
        .unwrap_or((Side::Right, Side::Left))
}
