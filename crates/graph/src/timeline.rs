use std::time::SystemTime;

use crate::{Graph, NodeKind};

/// A graph as it grew, with one file after the other in the order in which they were made.
#[derive(Clone, Debug)]
pub struct Timeline {
    graph: Graph,
    /// How many files come before each node. A tag and a missing note come with the first file that
    /// links to them.
    ages: Vec<u32>,
    times: Vec<SystemTime>,
}

impl Timeline {
    pub fn new(graph: Graph) -> Self {
        let nodes = graph.nodes.iter().zip(0..);
        let files =
            nodes.filter(|(node, _)| matches!(node.kind, NodeKind::Note | NodeKind::Attachment));
        let files = files.map(|(node, place)| {
            let time = node.time.unwrap_or(SystemTime::UNIX_EPOCH);
            (time, &*node.name, place)
        });
        let mut files: Vec<(_, _, u32)> = files.collect();
        files.sort_unstable();
        let mut ages = vec![u32::MAX; graph.nodes.len()];
        for ((_, _, place), age) in files.iter().zip(0..) {
            ages[*place as usize] = age;
        }
        let times = files.iter().map(|(time, ..)| *time).collect();
        for link in &graph.links {
            let (from, to) = (link.from as usize, link.to as usize);
            if matches!(graph.nodes[to].kind, NodeKind::Tag | NodeKind::Missing) {
                ages[to] = ages[to].min(ages[from]);
            }
        }
        Self { graph, ages, times }
    }

    /// How many files there are in the end.
    pub fn files(&self) -> usize {
        self.times.len()
    }

    /// When the last of the first `count` files was made.
    pub fn time(&self, count: usize) -> Option<SystemTime> {
        self.times.get(count.checked_sub(1)?).copied()
    }

    /// The graph when it had only `count` files.
    pub fn first(&self, count: usize) -> Graph {
        let ages = self.ages.iter();
        let keeps: Vec<_> = ages.map(|age| (*age as usize) < count).collect();
        self.graph.part(&keeps, |_| true)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use pretty_assertions::assert_eq;

    use super::*;
    use crate::{Link, Node};

    fn day(day: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(day * 86_400)
    }

    #[test]
    fn a_graph_grows_in_the_order_in_which_its_files_were_made() {
        let node = |kind, name: &str, time: Option<u64>| Node {
            kind,
            name: name.into(),
            time: time.map(day),
        };
        let nodes = vec![
            node(NodeKind::Note, "Late.md", Some(3)),
            node(NodeKind::Note, "Early.md", Some(1)),
            node(NodeKind::Attachment, "photo.png", Some(2)),
            node(NodeKind::Tag, "both", None),
            node(NodeKind::Missing, "only late", None),
        ];
        let links = [(0, 1), (0, 3), (0, 4), (1, 2), (1, 3)];
        let links = links.map(|(from, to)| Link { from, to }).to_vec();
        let graph = Graph { nodes, links };
        let timeline = Timeline::new(graph.clone());
        let first = |count| {
            let graph = timeline.first(count);
            let names = graph.nodes.iter().map(|node| node.name.to_string());
            (names.collect::<Vec<_>>().join(" "), graph.links.len())
        };
        assert_eq!(first(0), (String::new(), 0));
        assert_eq!(first(1), ("Early.md both".to_owned(), 1));
        assert_eq!(first(2), ("Early.md photo.png both".to_owned(), 2));
        assert_eq!(timeline.first(timeline.files()), graph);
        assert_eq!((timeline.time(0), timeline.time(2)), (None, Some(day(2))));
    }
}
