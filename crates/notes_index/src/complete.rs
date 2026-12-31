use std::{ops::Range, sync::Arc};

use imbl::Vector;
use markdown::{Block, BlockKind, Document, Inline, InlineKind, Replacement};
use rustc_hash::FxHashMap;
use search::{CancelToken, Cancelled, Candidate, FuzzyMatch, FuzzySet};
use vault::VaultPath;

use crate::{
    Heading, Note, Snapshot,
    extract::visit_items,
    snapshot::{File, FileId},
};

/// How many files share one prepared part of the names. An edit prepares one part again.
const PART: usize = 512;

/// The names of the notes, prepared for a fuzzy search.
#[derive(Clone, Default)]
pub(crate) struct NoteNames {
    /// By file id. A part is missing after one of its files changed.
    parts: Vector<Option<Arc<Part>>>,
    /// The place of the first name of each part in the list of all names.
    starts: Arc<[usize]>,
    all: FuzzySet,
}

struct Part {
    names: Vec<Name>,
    set: FuzzySet,
}

struct Name {
    file: FileId,
    /// The place of an alias in its note, or nothing for the path of the file.
    alias: Option<usize>,
}

/// The tags in the order of their use, prepared for a fuzzy search.
pub(crate) struct TagNames {
    tags: Vec<(String, usize)>,
    set: FuzzySet,
}

/// A file to put after `[[`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSuggestion<'a> {
    pub path: &'a VaultPath,
    /// The alias that matched, for `[[note|alias]]`.
    pub alias: Option<&'a str>,
    /// The parts to highlight in the alias, or else in [`file_label`].
    pub ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TagSuggestion<'a> {
    pub tag: &'a str,
    /// How many notes have the tag.
    pub count: usize,
    pub ranges: Vec<Range<usize>>,
}

/// A name with the parts of it to highlight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameSuggestion<'a> {
    pub name: &'a str,
    pub ranges: Vec<Range<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeadingSuggestion<'a> {
    pub heading: Heading<'a>,
    /// The parts to highlight in the text of the heading.
    pub ranges: Vec<Range<usize>>,
}

/// A block that a link can name, whether it has an id yet or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkableBlock<'a> {
    /// The first line.
    pub passage: &'a str,
    pub range: Range<usize>,
    name: BlockName<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum BlockName<'a> {
    Known(&'a str),
    /// Where an id can go, and what comes before and after it.
    New {
        offset: usize,
        before: &'static str,
        after: &'static str,
    },
}

/// The text of a file in the list after `[[`: its path, without the extension of a note.
pub fn file_label(path: &VaultPath) -> &str {
    let text = path.as_str();
    if path.is_markdown() {
        text.rsplit_once('.').map_or(text, |(label, _)| label)
    } else {
        text
    }
}

impl NoteNames {
    /// Marks the names of a file as out of date.
    pub fn touch(&mut self, id: FileId) {
        let part = id.0 as usize / PART;
        while self.parts.len() <= part {
            self.parts.push_back(None);
        }
        self.parts.set(part, None);
    }

    /// Prepares the parts that are out of date.
    pub fn refresh(&mut self, files: &Vector<Option<Arc<File>>>) {
        if self.parts.iter().all(Option::is_some) {
            return;
        }
        for (index, part) in self.parts.iter_mut().enumerate() {
            part.get_or_insert_with(|| {
                let ids = index * PART..files.len().min((index + 1) * PART);
                let files =
                    ids.filter_map(|id| Some((FileId(id as u32), files.get(id)?.as_ref()?)));
                Arc::new(Part::new(files))
            });
        }
        let parts = || self.parts.iter().flatten();
        let mut len = 0;
        self.starts = parts()
            .map(|part| {
                let start = len;
                len += part.names.len();
                start
            })
            .collect();
        self.all = FuzzySet::join(parts().map(|part| &part.set));
    }

    fn name(&self, index: usize) -> Option<&Name> {
        let part = self
            .starts
            .partition_point(|start| *start <= index)
            .checked_sub(1)?;
        let offset = index - self.starts[part];
        self.parts.get(part)?.as_ref()?.names.get(offset)
    }

    /// The place of the path of a file in the list of all names.
    fn index_of(&self, id: FileId) -> Option<usize> {
        let part = id.0 as usize / PART;
        let names = &self.parts.get(part)?.as_ref()?.names;
        let offset = names.partition_point(|name| name.file < id);
        let is_found = names.get(offset).is_some_and(|name| name.file == id);
        is_found.then(|| self.starts.get(part).map(|start| start + offset))?
    }
}

impl Part {
    fn new<'a>(files: impl Iterator<Item = (FileId, &'a Arc<File>)>) -> Self {
        let mut names = Vec::new();
        let mut candidates = Vec::new();
        for (id, file) in files {
            names.push(Name {
                file: id,
                alias: None,
            });
            candidates.push(Candidate::path(file_label(&file.path)));
            for (index, alias) in file
                .note()
                .into_iter()
                .flat_map(|note| note.aliases())
                .enumerate()
            {
                names.push(Name {
                    file: id,
                    alias: Some(index),
                });
                candidates.push(Candidate::label(alias));
            }
        }
        Self {
            names,
            set: candidates.into_iter().collect(),
        }
    }
}

/// Every search takes the query as typed so far. It ranks the best match first and stops when the
/// token is cancelled. An empty query lists everything up to the limit.
impl Snapshot {
    /// Files for `[[`, by path or alias. `recent` lists files to prefer, the most recent first.
    pub fn suggest_files(
        &self,
        query: &str,
        recent: &[VaultPath],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<FileSuggestion<'_>>, Cancelled> {
        let recent = recent.iter().filter_map(|path| self.id(path));
        let recent: Vec<_> = recent
            .filter_map(|id| self.note_names.index_of(id))
            .collect();
        let found = self.note_names.all.search(query, &recent, limit, cancel)?;
        let suggestions = found.into_iter().filter_map(|found| {
            let name = self.note_names.name(found.index)?;
            let file = self.file(name.file)?;
            Some(FileSuggestion {
                path: &file.path,
                alias: match name.alias {
                    Some(index) => Some(file.note()?.aliases().nth(index)?),
                    None => None,
                },
                ranges: found.ranges,
            })
        });
        Ok(suggestions.collect())
    }

    /// Tags for `#`. Tags that match as well as each other come in the order of their use.
    pub fn suggest_tags(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<TagSuggestion<'_>>, Cancelled> {
        let names = self.tag_views.names.get_or_init(|| {
            let tags = self.tags();
            let tags: Vec<_> = tags
                .into_iter()
                .map(|(tag, count)| (tag.to_owned(), count))
                .collect();
            TagNames {
                set: tags.iter().map(|(tag, _)| Candidate::path(tag)).collect(),
                tags,
            }
        });
        let found = names.set.search(query, &[], limit, cancel)?;
        let suggestions = found.into_iter().map(|found| {
            let (tag, count) = &names.tags[found.index];
            TagSuggestion {
                tag,
                count: *count,
                ranges: found.ranges,
            }
        });
        Ok(suggestions.collect())
    }

    /// People for `@`: the given members, then everyone whom a note mentions.
    pub fn suggest_people<'a>(
        &'a self,
        query: &str,
        members: &'a [String],
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<NameSuggestion<'a>>, Cancelled> {
        let mentioned = self.mentions.keys().map(|name| &**name);
        let mentioned = mentioned.filter(|name| members.iter().all(|member| member != name));
        let names: Vec<_> = members
            .iter()
            .map(String::as_str)
            .chain(mentioned)
            .collect();
        let found = find_labels(&names, query, limit, cancel)?;
        let suggestions = found.into_iter().map(|found| NameSuggestion {
            name: names[found.index],
            ranges: found.ranges,
        });
        Ok(suggestions.collect())
    }
}

impl Note {
    /// Headings for `[[note#`.
    pub fn suggest_headings(
        &self,
        query: &str,
        limit: usize,
        cancel: &CancelToken,
    ) -> Result<Vec<HeadingSuggestion<'_>>, Cancelled> {
        let headings: Vec<_> = self.headings().collect();
        let texts: Vec<_> = headings.iter().map(|heading| heading.text).collect();
        let found = find_labels(&texts, query, limit, cancel)?;
        let suggestions = found.into_iter().map(|found| HeadingSuggestion {
            heading: headings[found.index].clone(),
            ranges: found.ranges,
        });
        Ok(suggestions.collect())
    }
}

fn find_labels(
    labels: &[&str],
    query: &str,
    limit: usize,
    cancel: &CancelToken,
) -> Result<Vec<FuzzyMatch>, Cancelled> {
    let set: FuzzySet = labels.iter().copied().map(Candidate::label).collect();
    set.search(query, &[], limit, cancel)
}

impl<'a> LinkableBlock<'a> {
    pub fn id(&self) -> Option<&'a str> {
        match self.name {
            BlockName::Known(id) => Some(id),
            BlockName::New { .. } => None,
        }
    }

    /// The change that gives the block an id, or nothing when it has one.
    pub fn name(&self, id: &str) -> Option<Replacement> {
        match self.name {
            BlockName::Known(_) => None,
            BlockName::New {
                offset,
                before,
                after,
            } => Some(Replacement {
                range: offset..offset,
                text: format!("{before}^{id}{after}"),
            }),
        }
    }
}

/// The blocks of a note for `[[note#^`. Headings are not among them, because links name those by
/// their text.
pub fn linkable_blocks(source: &str) -> Vec<LinkableBlock<'_>> {
    let Ok(document) = Document::parse(source) else {
        return Vec::new();
    };
    let ids: FxHashMap<_, _> = document
        .block_ids()
        .map(|block| (block.target, &source[block.id]))
        .collect();
    let mut blocks = Vec::new();
    let mut add = |range: Range<usize>, inline_end: Option<usize>| {
        let first_line = source[range.clone()].lines().next().unwrap_or_default();
        let name = match (ids.get(&range), inline_end) {
            (Some(id), _) => BlockName::Known(id),
            (None, Some(offset)) => BlockName::New {
                offset,
                before: " ",
                after: "",
            },
            (None, None) => BlockName::New {
                offset: range.end,
                before: "\n\n",
                after: if is_alone_before(&source[range.end..]) {
                    ""
                } else {
                    "\n"
                },
            },
        };
        blocks.push(LinkableBlock {
            passage: first_line.trim(),
            range,
            name,
        });
    };
    for section in document.sections() {
        for block in section.blocks().iter().flat_map(Block::parts) {
            let range = section.resolve(block.span);
            match &block.kind {
                BlockKind::Paragraph(content) => {
                    let is_id = matches!(
                        content.as_slice(),
                        [Inline {
                            kind: InlineKind::BlockId { .. },
                            ..
                        }]
                    );
                    if !is_id {
                        add(range.clone(), Some(range.end));
                    }
                }
                BlockKind::List(list) => visit_items(section, list, &mut |section, item| {
                    let first = item.children.first();
                    let text = first
                        .filter(|block| matches!(block.kind, BlockKind::Paragraph(_)))
                        .map(|block| section.resolve(block.span).end);
                    if text.is_some() {
                        add(section.resolve(item.span), text);
                    }
                }),
                BlockKind::Heading(_)
                | BlockKind::ThematicBreak
                | BlockKind::LinkDefinition(_)
                | BlockKind::FootnoteDefinition(_)
                | BlockKind::Conflict(_)
                | BlockKind::Comment(_) => {}
                BlockKind::Code(_)
                | BlockKind::Html(_)
                | BlockKind::Math(_)
                | BlockKind::Quote(_)
                | BlockKind::Table(_) => add(range, None),
            }
        }
    }
    blocks
}

/// Tells whether a line that ends here has a blank line or nothing after it.
fn is_alone_before(rest: &str) -> bool {
    rest.lines()
        .nth(1)
        .is_none_or(|line| line.trim().is_empty())
}
