use std::{sync::Arc, time::SystemTime};

use notes_index::Snapshot;
use rustc_hash::FxHashMap;
use vault::Entry;

/// Nodes and the links between them, which name them by their place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub(crate) nodes: Vec<Node>,
    pub(crate) links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    /// The path of a file, a tag without `#`, or what a link names that does not exist.
    pub name: Arc<str>,
    /// When the file was made, or else when it changed. Only files have a time.
    pub time: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NodeKind {
    Note,
    /// A file that is not a note, such as a picture or a canvas.
    Attachment,
    Tag,
    /// Something that notes link to and that is not there.
    Missing,
}

/// Two nodes have one link for each direction at most.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link {
    pub from: u32,
    pub to: u32,
}

impl Graph {
    /// `files` are the files that may show. What links to another file, or to none,
    /// leaves no trace of it.
    pub fn read<'a>(files: impl IntoIterator<Item = &'a Entry>, notes: &Snapshot) -> Self {
        let mut graph = Self::default();
        let mut places: FxHashMap<&str, u32> = FxHashMap::default();
        for file in files {
            let Some(stamp) = file.stamp() else {
                continue;
            };
            let path = file.path();
            let kind = match path.is_markdown() {
                true => NodeKind::Note,
                false => NodeKind::Attachment,
            };
            let time = stamp.made().unwrap_or(stamp.modified);
            let place = graph.add(kind, path.as_str(), Some(time));
            places.insert(path.as_str(), place);
        }
        for (path, sources) in notes.linked_files() {
            let Some(to) = places.get(path.as_str()) else {
                continue;
            };
            let sources = sources.filter_map(|source| places.get(source.as_str()));
            let links = sources.map(|from| Link {
                from: *from,
                to: *to,
            });
            graph
                .links
                .extend(links.filter(|link| link.from != link.to));
        }
        let mut tags: FxHashMap<&str, u32> = FxHashMap::default();
        for (path, note) in notes.notes() {
            let Some(from) = places.get(path.as_str()) else {
                continue;
            };
            for tag in note.tags() {
                let to = *tags
                    .entry(tag)
                    .or_insert_with(|| graph.add(NodeKind::Tag, tag, None));
                graph.links.push(Link { from: *from, to });
            }
        }
        graph.links.sort_unstable();
        graph.links.dedup();
        graph
    }

    /// Adds what the notes of this graph link to and no file has. Never do this for someone who cannot
    /// open all of the vault: a file that is closed to them looks the same, and its name would show.
    pub fn with_missing(mut self, notes: &Snapshot) -> Self {
        let missing: Vec<_> = {
            let files = self.nodes.iter().zip(0..);
            let files = files.filter(|(node, _)| node.kind != NodeKind::Tag);
            let places: FxHashMap<&str, u32> =
                files.map(|(node, place)| (&*node.name, place)).collect();
            let missing = notes.missing_notes().into_iter().map(|missing| {
                let sources = missing.sources.iter();
                let sources = sources.filter_map(|source| places.get(source.as_str()).copied());
                (missing.target, sources.collect::<Vec<_>>())
            });
            missing.filter(|(_, sources)| !sources.is_empty()).collect()
        };
        for (target, sources) in missing {
            let to = self.add(NodeKind::Missing, target, None);
            let links = sources.into_iter().map(|from| Link { from, to });
            self.links.extend(links);
        }
        self.links.sort_unstable();
        self.links.dedup();
        self
    }

    fn add(&mut self, kind: NodeKind, name: &str, time: Option<SystemTime>) -> u32 {
        let place = self.nodes.len() as u32;
        self.nodes.push(Node {
            kind,
            name: name.into(),
            time,
        });
        place
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// In order, without one that comes twice.
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// How many links lead to each node.
    pub fn references(&self) -> Vec<u32> {
        let mut references = vec![0; self.nodes.len()];
        for link in &self.links {
            references[link.to as usize] += 1;
        }
        references
    }

    /// The part with only these nodes and those links between them that `shows` accepts.
    pub(crate) fn part(&self, keeps: &[bool], shows: impl Fn(&Link) -> bool) -> Self {
        let mut places = vec![u32::MAX; self.nodes.len()];
        let mut nodes = Vec::new();
        for ((node, keeps), place) in self.nodes.iter().zip(keeps).zip(&mut places) {
            if *keeps {
                *place = nodes.len() as u32;
                nodes.push(node.clone());
            }
        }
        let links = self.links.iter().filter(|link| shows(link));
        let links = links.filter_map(|link| {
            let (from, to) = (places[link.from as usize], places[link.to as usize]);
            (from != u32::MAX && to != u32::MAX).then_some(Link { from, to })
        });
        Self {
            links: links.collect(),
            nodes,
        }
    }
}
