use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Bound,
};

use vault::VaultPath;

use crate::{Snapshot, snapshot::FileId};

/// The tags of a vault, with a parent for each part of `work/project`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TagTree {
    pub roots: Vec<TagNode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagNode {
    /// The whole tag, in lower case and without `#`.
    pub tag: String,
    /// How many notes have this tag or one below it.
    pub count: usize,
    /// The most used first, then by name.
    pub children: Vec<TagNode>,
}

impl TagNode {
    /// The last part of the tag.
    pub fn name(&self) -> &str {
        self.tag
            .rsplit_once('/')
            .map_or(&self.tag, |(_, name)| name)
    }
}

#[derive(Default)]
struct Branch {
    notes: BTreeSet<FileId>,
    children: BTreeMap<String, Branch>,
}

impl Snapshot {
    /// Every tag with the number of notes that have exactly this one, the most used first.
    pub fn tags(&self) -> Vec<(&str, usize)> {
        let mut tags: Vec<_> = self
            .tags
            .iter()
            .map(|(tag, notes)| (&**tag, notes.len()))
            .collect();
        tags.sort_by(|(left, left_count), (right, right_count)| {
            (right_count.cmp(left_count)).then_with(|| self.collation.compare(left, right))
        });
        tags
    }

    /// Built on the first call after a tag changed, and then kept.
    pub fn tag_tree(&self) -> &TagTree {
        self.tag_views.tree.get_or_init(|| {
            let mut root = Branch::default();
            for (tag, notes) in &self.tags {
                let mut branch = &mut root;
                for part in tag.split('/').filter(|part| !part.is_empty()) {
                    branch = branch.children.entry(part.to_owned()).or_default();
                    branch.notes.extend(notes.iter().copied());
                }
            }
            TagTree {
                roots: self.tag_nodes(root, ""),
            }
        })
    }

    fn tag_nodes(&self, branch: Branch, parent: &str) -> Vec<TagNode> {
        let nodes = branch.children.into_iter().map(|(name, child)| {
            let tag = match parent {
                "" => name,
                parent => format!("{parent}/{name}"),
            };
            TagNode {
                count: child.notes.len(),
                children: self.tag_nodes(child, &tag),
                tag,
            }
        });
        let mut nodes: Vec<_> = nodes.collect();
        nodes.sort_by(|left, right| {
            (right.count.cmp(&left.count))
                .then_with(|| self.collation.compare(left.name(), right.name()))
        });
        nodes
    }

    /// The notes with this tag or one below it, by path.
    pub fn notes_with_tag(&self, tag: &str) -> Vec<&VaultPath> {
        let tag = tag.to_lowercase();
        let below = format!("{tag}/");
        let range = (Bound::Included(below.as_str()), Bound::Unbounded);
        let children = self
            .tags
            .range::<_, str>(range)
            .take_while(|(other, _)| other.starts_with(&below))
            .map(|(_, notes)| notes);
        let notes = self.tags.get(tag.as_str()).into_iter().chain(children);
        let notes: BTreeSet<FileId> = notes.flat_map(|notes| notes.iter().copied()).collect();
        self.paths_of(notes)
    }
}
