//! What the tab shows, made away from the main thread.

use std::sync::Arc;

use graph::{Around, Filters, Forces, Graph, Layout, Node, NodeKind, Place, Timeline};
use rustc_hash::FxHashMap;
use search::{CancelToken, Cancelled, Filter, PreparedFilter};
use settings::Exclusions;
use vault::{Vault, VaultPath};

use crate::options::LocalLinks;

/// Nodes of two kinds can have the same name.
pub(crate) type Key = (NodeKind, Arc<str>);

pub(crate) fn key(node: &Node) -> Key {
    (node.kind, node.name.clone())
}

/// What the graph is read from.
#[derive(Clone)]
pub(crate) struct Source {
    /// Gives the texts that a search has to read.
    pub vault: Vault,
    pub files: vault::Snapshot,
    pub exclusions: Exclusions,
    pub notes: notes_index::Snapshot,
    pub words: search::Snapshot,
    /// Whether this person can open all of the vault. A link to a note that is closed to them looks
    /// like one to a note that does not exist, so they see neither.
    pub sees_everything: bool,
}

/// A graph with what the screen needs to know of each node.
pub(crate) struct Shown {
    pub graph: Graph,
    /// How many links lead to each node.
    pub references: Vec<u32>,
    /// The note that a local graph is about.
    pub center: Option<usize>,
}

/// What a local graph is about.
pub(crate) struct Near {
    pub note: Option<VaultPath>,
    pub links: LocalLinks,
}

impl Shown {
    fn is_same(&self, graph: &Graph, center: Option<usize>) -> bool {
        let (known, nodes) = (self.graph.nodes(), graph.nodes());
        self.center == center
            && self.graph.links() == graph.links()
            && known.len() == nodes.len()
            && known
                .iter()
                .zip(nodes)
                .all(|(known, node)| (known.kind, &known.name) == (node.kind, &node.name))
    }
}

/// How much of the graph shows while it grows again.
pub(crate) struct Moment {
    /// Nothing until it was made from this source and these filters.
    pub timeline: Option<Arc<Timeline>>,
    /// The part of the files that are there, from 0 to 1.
    pub part: f32,
}

/// At least one, as there is nothing to see otherwise.
pub(crate) fn files_at(part: f32, timeline: &Timeline) -> usize {
    (part * timeline.files() as f32).ceil().max(1.) as usize
}

pub(crate) struct Question {
    pub source: Source,
    /// Everything in the vault, when it was read already from this source.
    pub whole: Option<Arc<Graph>>,
    pub search: Filter,
    /// The searches of the groups. An empty one has no files.
    pub groups: Vec<Filter>,
    /// The searches of the last answer, which need not read again what did not change.
    pub prepared: Arc<[PreparedFilter]>,
    /// Nothing for the graph of the whole vault.
    pub local: Option<Near>,
    /// Nothing for the graph of today.
    pub moment: Option<Moment>,
    /// Without the search, which has to be prepared, and what is near the note.
    pub filters: Filters,
    pub forces: Forces,
    /// What shows now, and where its nodes are.
    pub shown: Option<Arc<Shown>>,
    pub places: Arc<[Place]>,
    /// Where nodes were that do not show now.
    pub known: Arc<FxHashMap<Key, Place>>,
}

pub(crate) struct Answer {
    pub whole: Arc<Graph>,
    /// Only for a question about a moment.
    pub timeline: Option<Arc<Timeline>>,
    /// Nothing when the same nodes and links show already.
    pub change: Option<Change>,
    /// The group of each node that shows.
    pub groups: Arc<[Option<u32>]>,
    pub prepared: Arc<[PreparedFilter]>,
}

pub(crate) struct Change {
    pub shown: Arc<Shown>,
    pub layout: Layout,
    pub known: Arc<FxHashMap<Key, Place>>,
}

impl Source {
    fn read(&self) -> Graph {
        let files = self.exclusions.visible(&self.files);
        let graph = Graph::read(files, &self.notes);
        match self.sees_everything {
            true => graph.with_missing(&self.notes),
            false => graph,
        }
    }

    fn text(&self, path: &str) -> Option<Arc<str>> {
        let note = self.vault.read(&VaultPath::parse(path).ok()?);
        let note = note.inspect_err(|error| log::debug!("left out of a search: {error}"));
        Some(notes_index::SearchText::of(&note.ok()?).text)
    }
}

impl Near {
    fn find(&self, graph: &Graph) -> Option<usize> {
        let note = self.note.as_ref()?.as_str();
        let mut nodes = graph.nodes().iter();
        nodes.position(|node| {
            matches!(node.kind, NodeKind::Note | NodeKind::Attachment) && &*node.name == note
        })
    }

    fn part(&self, whole: &Graph, filters: Filters, notes: &notes_index::Snapshot) -> Graph {
        let Some(center) = self.find(whole) else {
            return Graph::default();
        };
        let around = Some(Around {
            center: center as u32,
            depth: self.links.depth,
            incoming: self.links.incoming,
            outgoing: self.links.outgoing,
            neighbors: self.links.neighbors,
        });
        whole.filtered(&Filters { around, ..filters }, notes)
    }
}

impl Question {
    pub fn answer(self, cancel: &CancelToken) -> Result<Answer, Cancelled> {
        let whole = self.whole.clone();
        let whole = whole.unwrap_or_else(|| Arc::new(self.source.read()));
        let search = match self.search.is_empty() {
            true => None,
            false => Some(self.prepare(&self.search, cancel)?),
        };
        let asked = (0..).zip(&self.groups);
        let asked = asked.filter(|(_, group)| !group.is_empty());
        let (indexes, groups): (Vec<u32>, Vec<_>) = asked.unzip();
        let groups = groups.into_iter().map(|group| self.prepare(group, cancel));
        let groups: Vec<_> = groups.collect::<Result<_, _>>()?;
        let (graph, timeline) = match &self.moment {
            None => (self.filtered(&whole, search.clone()), None),
            Some(moment) => {
                let timeline = match &moment.timeline {
                    Some(timeline) => timeline.clone(),
                    None => Arc::new(Timeline::new(self.filtered(&whole, search.clone()))),
                };
                let graph = timeline.first(files_at(moment.part, &timeline));
                (graph, Some(timeline))
            }
        };
        let center = self.local.as_ref().and_then(|near| near.find(&graph));
        let found = graph.groups(&groups, &self.source.notes).into_iter();
        let found = found.map(|found| found.map(|group| indexes[group as usize]));
        let found = found.collect();
        let prepared = search.into_iter().chain(groups).collect();
        let shown = self.shown.as_deref();
        if shown.is_some_and(|shown| shown.is_same(&graph, center)) {
            return Ok(Answer {
                whole,
                timeline,
                change: None,
                groups: found,
                prepared,
            });
        }
        let mut known = self.known;
        if let Some(shown) = shown {
            let places = shown.graph.nodes().iter().zip(&*self.places);
            Arc::make_mut(&mut known).extend(places.map(|(node, place)| (key(node), *place)));
        }
        let layout = Layout::new(&graph, self.forces, |node| known.get(&key(node)).copied());
        let references = graph.references();
        let shown = Arc::new(Shown {
            graph,
            references,
            center,
        });
        let change = Some(Change {
            shown,
            layout,
            known,
        });
        Ok(Answer {
            whole,
            timeline,
            change,
            groups: found,
            prepared,
        })
    }

    fn prepare(&self, search: &Filter, cancel: &CancelToken) -> Result<PreparedFilter, Cancelled> {
        let read = |path: &str| self.source.text(path);
        search.prepare(&self.source.words, &self.prepared, read, cancel)
    }

    fn filtered(&self, whole: &Graph, search: Option<PreparedFilter>) -> Graph {
        let filters = Filters {
            search,
            ..self.filters.clone()
        };
        let notes = &self.source.notes;
        match &self.local {
            None => whole.filtered(&filters, notes),
            Some(near) => near.part(whole, filters, notes),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use graph::NodeKind;
    use notes_index::Index;
    use pretty_assertions::assert_eq;
    use vault::Vault;

    use super::*;

    /// The names that show with every option on.
    fn names(sees_everything: bool, search: &str) -> Vec<String> {
        let folder = tempfile::tempdir().unwrap();
        for (path, text) in [
            ("Plan.md", "[[Salaries]] [[Ideas]] [[Old]]"),
            ("Ideas.md", "[pay](Salaries.md)"),
            ("Old.md", "[[Left]]"),
        ] {
            fs::write(folder.path().join(path), text).unwrap();
        }
        let (vault, _) = Vault::open(folder.path()).unwrap();
        let files = vault.snapshot();
        let mut index = Index::open(vault.clone(), &files).unwrap();
        while index.read_batch() {}
        let question = Question {
            source: Source {
                vault,
                files,
                exclusions: Exclusions::new(&["Old.md"]).unwrap(),
                notes: index.snapshot(),
                words: search::Snapshot::default(),
                sees_everything,
            },
            whole: None,
            search: Filter::parse(search).unwrap(),
            groups: Vec::new(),
            prepared: Arc::default(),
            local: None,
            moment: None,
            filters: Filters {
                search: None,
                tags: true,
                attachments: true,
                missing: true,
                orphans: true,
                around: None,
            },
            forces: Forces::default(),
            shown: None,
            places: Arc::default(),
            known: Arc::default(),
        };
        let answer = question.answer(&CancelToken::new()).unwrap();
        let shown = answer.change.unwrap().shown;
        let has_missing = |graph: &Graph| {
            let mut nodes = graph.nodes().iter();
            nodes.any(|node| node.kind == NodeKind::Missing)
        };
        assert_eq!(has_missing(&answer.whole), sees_everything);
        let nodes = shown.graph.nodes().iter();
        nodes.map(|node| node.name.to_string()).collect()
    }

    #[test]
    fn who_cannot_open_everything_never_gets_the_name_of_a_missing_file() {
        let files = ["Ideas.md", "Plan.md"];
        assert_eq!(names(false, ""), files);
        assert_eq!(names(false, "path:salaries"), [""; 0]);
        let all = names(true, "");
        assert_eq!(all[..2], files);
        assert!(all[2..].iter().all(|name| name.contains("Salaries")));
        assert!(all.len() > 2);
    }
}
