use std::borrow::Cow;

use notes_index::{Note, Snapshot};
use properties::value_list;
use search::{PreparedFilter, Subject};
use vault::VaultPath;

use crate::{Around, Graph, Node, NodeKind};

/// What of a vault a graph shows.
#[derive(Clone, Debug)]
pub struct Filters {
    /// Decides about files. Tags and missing notes stay with the notes that lead to them.
    pub search: Option<PreparedFilter>,
    pub tags: bool,
    pub attachments: bool,
    /// Notes that do not exist.
    pub missing: bool,
    /// Files without a link to anything that shows.
    pub orphans: bool,
    /// Leaves only what is near a node. Then there are no orphans but that node.
    pub around: Option<Around>,
}

impl Default for Filters {
    fn default() -> Self {
        Self {
            search: None,
            tags: false,
            attachments: false,
            missing: true,
            orphans: true,
            around: None,
        }
    }
}

/// A file of a graph as a filter of the search sees it.
pub struct GraphFile<'a> {
    path: &'a str,
    note: Option<&'a Note>,
}

impl<'a> GraphFile<'a> {
    /// `None` for what is not a file.
    pub fn of(node: &'a Node, notes: &'a Snapshot) -> Option<Self> {
        let note = match node.kind {
            NodeKind::Note => VaultPath::parse(&node.name)
                .ok()
                .and_then(|path| notes.note(&path)),
            NodeKind::Attachment => None,
            NodeKind::Tag | NodeKind::Missing => return None,
        };
        Some(Self {
            path: &node.name,
            note: note.map(|note| &**note),
        })
    }
}

impl Subject for GraphFile<'_> {
    fn path(&self) -> &str {
        self.path
    }

    fn tags(&self) -> impl Iterator<Item = &str> {
        self.note.into_iter().flat_map(Note::tags)
    }

    fn property(&self, name: &str) -> Option<Vec<Cow<'_, str>>> {
        let mut properties = self.note?.properties().iter();
        let (_, value) = properties.find(|(key, _)| key.to_lowercase() == name.to_lowercase())?;
        let values = value_list(Some(value)).iter();
        Some(values.map(|value| value.to_text()).collect())
    }
}

impl Graph {
    /// For each node, the first of these searches that finds its file.
    pub fn groups(&self, searches: &[PreparedFilter], notes: &Snapshot) -> Vec<Option<u32>> {
        let group = |node: &Node| {
            let file = GraphFile::of(node, notes)?;
            let mut searches = searches.iter().zip(0..);
            searches.find_map(|(search, index)| search.accepts(&file).then_some(index))
        };
        match searches.is_empty() {
            true => vec![None; self.nodes.len()],
            false => self.nodes.iter().map(group).collect(),
        }
    }

    /// What these filters leave. `notes` is what the graph was read from.
    pub fn filtered(&self, filters: &Filters, notes: &Snapshot) -> Self {
        let accepts = |node: &Node| {
            filters.search.as_ref().is_none_or(|search| {
                GraphFile::of(node, notes).is_some_and(|file| search.accepts(&file))
            })
        };
        let mut keeps: Vec<_> = self
            .nodes
            .iter()
            .map(|node| match node.kind {
                NodeKind::Note => accepts(node),
                NodeKind::Attachment => filters.attachments && accepts(node),
                NodeKind::Tag => {
                    let asked = filters.search.as_ref();
                    filters.tags && asked.is_none_or(|search| search.shows_tag(&node.name))
                }
                NodeKind::Missing => filters.missing,
            })
            .collect();
        if let Some(around) = &filters.around {
            let nearby = around.find(self, &mut keeps);
            return self.part(&keeps, |link| nearby.shows(link));
        }
        let mut is_linked = vec![false; self.nodes.len()];
        for link in &self.links {
            let (from, to) = (link.from as usize, link.to as usize);
            if keeps[from] && keeps[to] {
                is_linked[from] = true;
                is_linked[to] = true;
            }
        }
        for ((node, keeps), is_linked) in self.nodes.iter().zip(&mut keeps).zip(is_linked) {
            let is_file = matches!(node.kind, NodeKind::Note | NodeKind::Attachment);
            *keeps &= is_linked || is_file && filters.orphans;
        }
        self.part(&keeps, |_| true)
    }
}
