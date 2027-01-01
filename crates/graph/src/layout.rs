use std::{
    ops::{Add, AddAssign, Mul, Sub},
    thread,
};

use rustc_hash::FxHashMap;

use crate::{Graph, Node, quad_tree::QuadTree};

/// A step moves everything less than the one before, until it is not worth another one.
const COOLING: f32 = 0.0228;
const COLD: f32 = 0.001;
/// How warm it stays while something is held, so that the others make room.
const HELD_WARMTH: f32 = 0.3;
/// How warm a graph starts whose nodes all have a place already.
const LEAST_WARMTH: f32 = 0.05;
/// What is left of the speed after a step.
const GLIDE: f32 = 0.6;
/// What the strengths of people mean in the calculation.
const CENTER: f32 = 0.2;
const REPEL: f32 = 200.;
/// Below this, threads cost more than they save.
const FEWEST_FOR_THREADS: usize = 2_000;
const MOST_THREADS: usize = 4;

/// Where something is, or how far it goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
}

/// What moves the nodes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Forces {
    /// Pulls everything to the middle, from 0 to 1.
    pub center: f32,
    /// Pushes nodes away from each other, from 0 to 20.
    pub repel: f32,
    /// How tight links are, from 0 to 1.
    pub link: f32,
    /// How long links want to be.
    pub distance: f32,
}

impl Default for Forces {
    fn default() -> Self {
        Self {
            center: 0.5,
            repel: 10.,
            link: 1.,
            distance: 250.,
        }
    }
}

/// The places of the nodes of a graph while forces move them.
///
/// The same graph always comes to the same picture, on any number of threads.
#[derive(Clone, Debug)]
pub struct Layout {
    forces: Forces,
    places: Vec<Place>,
    speeds: Vec<Place>,
    springs: Vec<Spring>,
    warmth: f32,
    held: Option<(usize, Place)>,
    tree: QuadTree,
    pushes: Vec<Place>,
}

#[derive(Clone, Copy, Debug)]
struct Spring {
    from: u32,
    to: u32,
    /// The end with fewer links moves more, by this part.
    share: f32,
    /// Nodes with many links would fly apart with the whole strength of each.
    strength: f32,
}

impl Layout {
    /// Nodes that `known` has stay near their places, and new ones begin beside what they link to.
    /// The more nodes are new, the more the others move.
    pub fn new(graph: &Graph, forces: Forces, known: impl Fn(&Node) -> Option<Place>) -> Self {
        let nodes = graph.nodes();
        let mut ends = vec![0u32; nodes.len()];
        // A link there and one back pull as one.
        let mut pairs: Vec<_> = graph.links().iter().collect();
        pairs.sort_unstable_by_key(|link| (link.from.min(link.to), link.from.max(link.to)));
        pairs.dedup_by_key(|link| (link.from.min(link.to), link.from.max(link.to)));
        for link in &pairs {
            ends[link.from as usize] += 1;
            ends[link.to as usize] += 1;
        }
        let springs = pairs.iter().map(|link| {
            let (from, to) = (ends[link.from as usize], ends[link.to as usize]);
            Spring {
                from: link.from,
                to: link.to,
                share: from as f32 / (from + to) as f32,
                strength: 1. / from.min(to) as f32,
            }
        });
        let springs: Vec<_> = springs.collect();
        let mut beside: FxHashMap<u32, Place> = FxHashMap::default();
        let found: Vec<_> = nodes.iter().map(known).collect();
        for Spring { from, to, .. } in &springs {
            match (found[*from as usize], found[*to as usize]) {
                (Some(place), None) => _ = beside.entry(*to).or_insert(place),
                (None, Some(place)) => _ = beside.entry(*from).or_insert(place),
                _ => {}
            }
        }
        let new = found.iter().filter(|place| place.is_none()).count();
        let part = new as f32 / nodes.len().max(1) as f32;
        let warmth = LEAST_WARMTH + (1. - LEAST_WARMTH) * part;
        let radius = forces.distance * (nodes.len() as f32).sqrt() / 2.;
        let places = nodes.iter().zip(found).zip(0..);
        let places = places.map(|((node, found), index)| {
            let (angle, length) = direction(&node.name);
            let away = Place::new(angle.cos(), angle.sin());
            found.unwrap_or_else(|| match beside.get(&index) {
                Some(place) => *place + away * (forces.distance * (0.2 + 0.3 * length)),
                None => away * (radius * length.sqrt()),
            })
        });
        Self {
            forces,
            places: places.collect(),
            speeds: vec![Place::default(); nodes.len()],
            pushes: vec![Place::default(); nodes.len()],
            springs,
            warmth,
            held: None,
            tree: QuadTree::default(),
        }
    }

    pub fn places(&self) -> &[Place] {
        &self.places
    }

    pub fn is_settled(&self) -> bool {
        self.held.is_none() && self.warmth < COLD
    }

    /// How much a step moves, where 1 is as much as at the start.
    pub fn warmth(&self) -> f32 {
        self.warmth
    }

    /// Moves everything again, unless the forces are the same.
    pub fn set_forces(&mut self, forces: Forces) {
        if self.forces != forces {
            self.forces = forces;
            self.warm(HELD_WARMTH);
        }
    }

    /// Lets things move again, where 1 is as much as at the start.
    pub fn warm(&mut self, warmth: f32) {
        self.warmth = self.warmth.max(warmth);
    }

    /// Keeps a node at a place while the others move around it. Nothing lets it go.
    pub fn hold(&mut self, held: Option<(usize, Place)>) {
        self.held = held.filter(|(node, _)| *node < self.places.len());
    }

    /// Moves everything once. Nothing happens when it [is settled](Self::is_settled).
    pub fn step(&mut self) {
        if self.is_settled() {
            return;
        }
        let aim = if self.held.is_some() { HELD_WARMTH } else { 0. };
        self.warmth += (aim - self.warmth) * COOLING;
        self.pull_links();
        self.push_apart();
        let center = self.forces.center * CENTER * self.warmth;
        let nodes = self.places.iter_mut().zip(&mut self.speeds);
        for ((place, speed), push) in nodes.zip(&self.pushes) {
            *speed = (*speed + *push - *place * center) * GLIDE;
            *place += *speed;
        }
        if let Some((node, place)) = self.held {
            self.places[node] = place;
            self.speeds[node] = Place::default();
        }
    }

    fn pull_links(&mut self) {
        let strength = self.forces.link * self.warmth;
        for spring in &self.springs {
            let (from, to) = (spring.from as usize, spring.to as usize);
            let apart = self.places[to] + self.speeds[to] - self.places[from] - self.speeds[from];
            let length = apart.squared().sqrt().max(1e-3);
            let pull = (length - self.forces.distance) / length * strength * spring.strength;
            self.speeds[to] += apart * (-pull * spring.share);
            self.speeds[from] += apart * (pull * (1. - spring.share));
        }
    }

    fn push_apart(&mut self) {
        self.tree.fill(&self.places);
        let strength = self.forces.repel * REPEL * self.warmth;
        let tree = &self.tree;
        let count = self.places.len();
        let threads = match count < FEWEST_FOR_THREADS {
            true => 1,
            false => thread::available_parallelism().map_or(1, usize::from),
        };
        let part = count.div_ceil(threads.min(MOST_THREADS)).max(1);
        let pushes = |start: usize| {
            let places = start..(start + part).min(count);
            places
                .map(|at| tree.push(at) * strength)
                .collect::<Vec<_>>()
        };
        let pushes: Vec<_> = thread::scope(|scope| {
            let others = (part..count).step_by(part);
            let others: Vec<_> = others
                .map(|start| scope.spawn(move || pushes(start)))
                .collect();
            let first = pushes(0);
            let others = others.into_iter().flat_map(|other| {
                other
                    .join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            });
            first.into_iter().chain(others).collect()
        });
        for (index, push) in self.tree.order().zip(pushes) {
            self.pushes[index] = push;
        }
    }
}

/// An angle, and a number from 0 to 1, that only depend on the name.
fn direction(name: &str) -> (f32, f32) {
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let part = |bits: u64| (bits & 0xffff) as f32 / 65_536.;
    (
        part(hash >> 32) * std::f32::consts::TAU,
        part(hash >> 16 ^ hash >> 48),
    )
}

impl Place {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub(crate) fn squared(self) -> f32 {
        self.x * self.x + self.y * self.y
    }
}

impl Add for Place {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self::new(self.x + other.x, self.y + other.y)
    }
}

impl AddAssign for Place {
    fn add_assign(&mut self, other: Self) {
        *self = *self + other;
    }
}

impl Sub for Place {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self::new(self.x - other.x, self.y - other.y)
    }
}

impl Mul<f32> for Place {
    type Output = Self;

    fn mul(self, by: f32) -> Self {
        Self::new(self.x * by, self.y * by)
    }
}
