use crate::{Graph, Link};

/// What is near one node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Around {
    /// The place of the node in the whole graph. It shows whatever the other filters say.
    pub center: u32,
    /// How many links away the others are at most.
    pub depth: u8,
    /// Whether to follow links to where they come from.
    pub incoming: bool,
    /// Whether to follow links to where they lead.
    pub outgoing: bool,
    /// Whether links show that were not followed, such as one between two nodes that are as far away.
    pub neighbors: bool,
}

const FAR: u8 = u8::MAX;

/// How far each node is, and which links were followed.
pub(crate) struct Nearby<'a> {
    around: &'a Around,
    distances: Vec<u8>,
}

impl Around {
    /// Goes only through what `keeps` has, and the center.
    pub(crate) fn find(&self, graph: &Graph, keeps: &mut [bool]) -> Nearby<'_> {
        let mut distances = vec![FAR; graph.nodes.len()];
        if let Some(center) = distances.get_mut(self.center as usize) {
            *center = 0;
            keeps[self.center as usize] = true;
        }
        for depth in 0..self.depth.min(FAR - 1) {
            let mut is_done = true;
            for link in &graph.links {
                let (from, to) = (link.from as usize, link.to as usize);
                let next = match (distances[from], distances[to]) {
                    (near, FAR) if near == depth && self.outgoing => to,
                    (FAR, near) if near == depth && self.incoming => from,
                    _ => continue,
                };
                if keeps[next] {
                    distances[next] = depth + 1;
                    is_done = false;
                }
            }
            if is_done {
                break;
            }
        }
        for (keeps, distance) in keeps.iter_mut().zip(&distances) {
            *keeps &= *distance != FAR;
        }
        Nearby {
            around: self,
            distances,
        }
    }
}

impl Nearby<'_> {
    pub fn shows(&self, link: &Link) -> bool {
        let [from, to] = [link.from, link.to].map(|node| self.distances[node as usize]);
        self.around.neighbors
            || self.around.outgoing && from.checked_add(1) == Some(to)
            || self.around.incoming && to.checked_add(1) == Some(from)
    }
}
