use std::{
    ops::{Deref, Range},
    slice,
    sync::{Arc, OnceLock},
};

use memchr::memchr_iter;
use rustc_hash::FxHashSet;

use crate::{
    Block, BlockKind, FootnoteDefinition, Frontmatter, LinkDefinition, List, ListItem, Marker,
    NoteLink, OutlineHeading, Span, Tag, Task,
    block::Items,
    block_parser::{Continuation, Delimiters, SectionContent, SectionParser},
    frontmatter,
    link::{Labels, footnote_key, label_key},
    metadata::{Entry, Metadata},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("a document cannot be longer than 4 GiB, but the source has {len} bytes")]
    SourceTooLarge { len: usize },
    #[error("the edit describes a source of {expected:?} bytes, but the source has {actual}")]
    EditMismatch {
        /// Absent when the edited range is outside the previous source.
        expected: Option<usize>,
        actual: usize,
    },
}

/// A replacement of `range` in the previous source by `inserted` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub range: Range<usize>,
    pub inserted: usize,
}

/// The parts of a document that an edit parsed again, as ranges of the new source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    /// The sections around the edit, or the frontmatter when the edit is inside it.
    pub edited: Range<usize>,
    /// Sections that refer to a label which the edit defined, took the definition of, or made lead
    /// somewhere else.
    pub referring: Vec<Range<usize>>,
}

/// A parsed note. It holds no copy of the source, and a clone shares every section.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    len: usize,
    frontmatter: Option<Arc<Frontmatter>>,
    slots: Vec<Slot>,
    labels: Arc<Labels>,
}

/// The labels that `old` or `new` pieces define, when they do not define the same.
fn touched_labels(old: &[Slot], new: &[Slot]) -> FxHashSet<Box<str>> {
    let definitions = |slots| {
        let slots: slice::Iter<Slot> = slots;
        slots.flat_map(|slot| slot.content.definitions.iter())
    };
    if definitions(old.iter()).eq(definitions(new.iter())) {
        return FxHashSet::default();
    }
    definitions(old.iter())
        .chain(definitions(new.iter()))
        .map(|definition| definition.key.clone())
        .collect()
}

/// A piece and its place in the source.
#[derive(Clone, Debug, PartialEq)]
struct Slot {
    start: usize,
    line: usize,
    continuation: Option<Continuation>,
    unclosed: Delimiters,
    content: Arc<SectionContent>,
    list: WholeList,
}

/// The list that starts in a slot and goes on in the next ones, without its items. It is made when
/// somebody reads it and is not a part of what makes two documents equal.
#[derive(Clone, Debug, Default)]
struct WholeList(OnceLock<Box<Block>>);

impl PartialEq for WholeList {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

/// The sections that replace `old` after an edit.
struct Reparsed {
    old: Range<usize>,
    slots: Vec<Slot>,
    source: Range<usize>,
    /// The line where the sections after `old` start, when there are any.
    next_line: usize,
}

impl Document {
    pub fn parse(source: &str) -> Result<Self, Error> {
        check_len(source)?;
        let frontmatter =
            frontmatter::locate(source).map(|bounds| Arc::new(Frontmatter::parse(source, bounds)));
        let mut document = Self {
            len: source.len(),
            frontmatter,
            slots: Vec::new(),
            labels: Arc::default(),
        };
        let reparsed = document.reparse(source, 0, None);
        document.replace(source, reparsed);
        Ok(document)
    }

    /// Updates the document to `source`, the result of applying `edit` to the previous source.
    ///
    /// The result equals `Document::parse(source)`. On an error the document does not change.
    pub fn edit(&mut self, source: &str, edit: &Edit) -> Result<Changes, Error> {
        check_len(source)?;
        let Range { start, end } = edit.range;
        let expected =
            (start <= end && end <= self.len).then(|| self.len - (end - start) + edit.inserted);
        if expected != Some(source.len()) {
            return Err(Error::EditMismatch {
                expected,
                actual: source.len(),
            });
        }

        let shift = |offset: usize| offset - end + start + edit.inserted;
        let old_body = self.body_start();
        let bounds = frontmatter::locate(source);
        let new_body = bounds.as_ref().map_or(0, |bounds| bounds.end);
        if start >= old_body && new_body == old_body {
            let from = self.slots.partition_point(|slot| slot.start <= start);
            let reparsed = self.reparse(source, from.saturating_sub(2), Some(edit));
            self.len = source.len();
            return Ok(self.replace(source, reparsed));
        }
        match bounds {
            Some(bounds) if old_body > 0 && end <= old_body && new_body == shift(old_body) => {
                self.frontmatter = Some(Arc::new(Frontmatter::parse(source, bounds)));
                self.len = source.len();
                let old_line = self.slots.first().map(|slot| slot.line);
                let new_line = self
                    .slots
                    .first()
                    .map(|slot| count_lines(&source[..shift(slot.start)]));
                if let (Some(old_line), Some(new_line)) = (old_line, new_line) {
                    for slot in &mut self.slots {
                        slot.start = shift(slot.start);
                        slot.line = slot.line - old_line + new_line;
                    }
                }
                Ok(Changes {
                    edited: 0..new_body,
                    referring: Vec::new(),
                })
            }
            _ => {
                *self = Self::parse(source)?;
                Ok(Changes {
                    edited: 0..source.len(),
                    referring: Vec::new(),
                })
            }
        }
    }

    /// Parses from section `from` until the result meets an old section after the edit.
    fn reparse(&self, source: &str, from: usize, edit: Option<&Edit>) -> Reparsed {
        let (mut position, mut line, mut continuation) = match self.slots.get(from) {
            Some(slot) if from > 0 => (slot.start, slot.line, slot.continuation),
            _ => {
                let body = self.body_start();
                (body, count_lines(&source[..body]), None)
            }
        };
        let start = position;
        let mut old_end = from;
        let mut slots = Vec::new();
        let mut parser = SectionParser::new(source, &self.labels);
        while let Some(section_start) = parser.skip_blank_lines(position) {
            line += count_lines(&source[position..section_start]);
            position = section_start;
            if let Some(edit) = edit
                && let Some(after_edit) =
                    section_start.checked_sub(edit.range.start + edit.inserted)
            {
                let old_start = edit.range.end + after_edit;
                while self
                    .slots
                    .get(old_end)
                    .is_some_and(|slot| slot.start < old_start)
                {
                    old_end += 1;
                }
                if self.slots.get(old_end).is_some_and(|slot| {
                    slot.start == old_start && slot.continuation == continuation
                }) {
                    break;
                }
            }
            let section = parser.parse(section_start, continuation);
            slots.push(Slot {
                start: section_start,
                line,
                continuation,
                unclosed: section.content.unclosed,
                content: Arc::new(section.content),
                list: WholeList::default(),
            });
            line += count_lines(&source[section_start..section.next]);
            position = section.next;
            continuation = section.continuation;
        }
        if parser.skip_blank_lines(position).is_none() {
            old_end = self.slots.len();
            position = source.len();
        }

        let unclosed = self.slots[..from]
            .iter()
            .fold(Delimiters::default(), |all, slot| all.union(slot.unclosed));
        let closed = unclosed.closed_in(&source[start..position]);
        if let Some(opener) = self.slots[..from]
            .iter()
            .position(|slot| slot.unclosed.intersects(closed))
        {
            return self.reparse(source, opener, edit);
        }
        Reparsed {
            old: from..old_end,
            slots,
            source: start..position,
            next_line: line,
        }
    }

    /// Puts parsed sections in place and parses again the ones whose references changed.
    fn replace(&mut self, source: &str, reparsed: Reparsed) -> Changes {
        let Reparsed {
            old,
            slots,
            source: range,
            next_line,
        } = reparsed;
        let touched = touched_labels(&self.slots[old.clone()], &slots);
        if let Some(next) = self.slots.get(old.end) {
            let (old_start, old_line) = (next.start, next.line);
            for slot in &mut self.slots[old.end..] {
                slot.start = slot.start - old_start + range.end;
                slot.line = slot.line - old_line + next_line;
            }
        }
        let first_of_list = self.slots[..old.start]
            .iter()
            .rposition(|slot| slot.continuation.is_none());
        if let Some(first) = first_of_list {
            self.slots[first].list = WholeList::default();
        }
        self.slots.splice(old, slots);
        let mut changes = Changes {
            edited: range,
            referring: Vec::new(),
        };
        if touched.is_empty() {
            return changes;
        }
        let before = self.update_labels(&touched);
        let is_changed = |key: &str| {
            let old = before.get(key);
            touched.contains(key) && old != self.labels.get(key)
        };
        let is_redefined = |key: &str| before.contains_key(key) != self.labels.contains_key(key);
        let mut parser = SectionParser::new(source, &self.labels);
        for slot in &mut self.slots {
            let lookups = slot.content.lookups.iter();
            let mut changed = lookups
                .map(|key| &**key)
                .filter(|key| is_changed(key))
                .peekable();
            if changed.peek().is_none() {
                continue;
            }
            if changed.any(is_redefined) {
                let section = parser.parse(slot.start, slot.continuation);
                slot.content = Arc::new(section.content);
            }
            let end = slot.start + slot.content.end();
            changes.referring.push(slot.start..end);
        }
        changes
    }

    /// Looks up `touched` labels again. Returns the labels from before.
    fn update_labels(&mut self, touched: &FxHashSet<Box<str>>) -> Arc<Labels> {
        let mut labels = Labels::clone(&self.labels);
        for key in touched {
            labels.remove(key);
        }
        let definitions = self.slots.iter().flat_map(|slot| &slot.content.definitions);
        for definition in definitions {
            if touched.contains(&definition.key) && !labels.contains_key(&definition.key) {
                labels.insert(definition.key.clone(), definition.destination.clone());
            }
        }
        std::mem::replace(&mut self.labels, Arc::new(labels))
    }

    fn body_start(&self) -> usize {
        self.frontmatter
            .as_ref()
            .map_or(0, |frontmatter| frontmatter.range().end)
    }

    /// The length of the source in bytes.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn frontmatter(&self) -> Option<&Frontmatter> {
        self.frontmatter.as_deref()
    }

    pub fn sections(&self) -> impl DoubleEndedIterator<Item = Section<'_>> {
        sections(&self.slots)
    }

    /// The sections that touch `range`.
    pub fn sections_in(&self, range: Range<usize>) -> impl DoubleEndedIterator<Item = Section<'_>> {
        let Range { mut start, mut end } = self.slots_in(range);
        while start < end && self.slots[start].continuation.is_some() {
            start -= 1;
        }
        while start < end
            && self
                .slots
                .get(end)
                .is_some_and(|slot| slot.continuation.is_some())
        {
            end += 1;
        }
        sections(&self.slots[start..end])
    }

    /// The pieces that touch `range`, for example the visible part of an editor.
    pub fn pieces_in(&self, range: Range<usize>) -> impl DoubleEndedIterator<Item = Piece<'_>> {
        self.slots[self.slots_in(range)]
            .iter()
            .map(|slot| Piece { slot })
    }

    fn slots_in(&self, range: Range<usize>) -> Range<usize> {
        let first = self
            .slots
            .partition_point(|slot| slot.start + slot.content.end() < range.start);
        let last = self.slots.partition_point(|slot| slot.start <= range.end);
        first..last.max(first)
    }

    pub fn headings(&self) -> impl Iterator<Item = Located<'_, OutlineHeading>> {
        self.located(|metadata| &metadata.headings)
    }

    /// Every wikilink to another note, also the ones inside inline code.
    pub fn links(&self) -> impl Iterator<Item = Located<'_, NoteLink>> {
        self.located(|metadata| &metadata.links)
    }

    /// Every tag in the body. The frontmatter has its own.
    pub fn tags(&self) -> impl Iterator<Item = Located<'_, Tag>> {
        self.located(|metadata| &metadata.tags)
    }

    pub fn tasks(&self) -> impl Iterator<Item = Located<'_, Task>> {
        self.located(|metadata| &metadata.tasks)
    }

    fn located<'a, T: 'a>(
        &'a self,
        entries: impl Fn(&'a Metadata) -> &'a Vec<Entry<T>>,
    ) -> impl Iterator<Item = Located<'a, T>> {
        self.slots.iter().flat_map(move |slot| {
            entries(&slot.content.metadata).iter().map(|entry| Located {
                piece: Piece { slot },
                line: slot.line + entry.line as usize,
                item: &entry.item,
            })
        })
    }

    pub fn block_ids(&self) -> impl Iterator<Item = BlockId> {
        let mut last = None::<Range<usize>>;
        let mut before = None;
        self.slots.iter().flat_map(move |slot| {
            let piece = Piece { slot };
            let block = slot.content.blocks.last();
            let block = block.map(|block| piece.resolve(block.span));
            if slot.continuation.is_some() {
                last = last
                    .take()
                    .zip(block)
                    .map(|(list, item)| list.start..item.end);
            } else {
                before = std::mem::replace(&mut last, block);
            }
            let before = before.clone();
            let ids = &slot.content.metadata.block_ids;
            ids.iter().filter_map(move |entry| {
                Some(BlockId {
                    id: piece.resolve(entry.id),
                    target: match entry.target {
                        Some(span) => piece.resolve(span),
                        None => before.clone()?,
                    },
                })
            })
        })
    }

    /// The distinct tags of the note in lower case: the frontmatter list, then the body.
    pub fn tag_names(&self, source: &str) -> Vec<String> {
        let mut seen = FxHashSet::default();
        let listed = self
            .frontmatter()
            .map(|frontmatter| frontmatter.string_list("tags"))
            .unwrap_or_default();
        let inline = self
            .tags()
            .map(|tag| source[tag.resolve(tag.name)].to_owned());
        listed
            .into_iter()
            .chain(inline)
            .map(|name| name.to_lowercase())
            .filter(|name| seen.insert(name.clone()))
            .collect()
    }

    /// Finds the definition that a reference link with this label uses.
    pub fn definition(&self, label: &str) -> Option<(Section<'_>, &LinkDefinition)> {
        let key = label_key(label);
        self.defined(&key, |block| match &block.kind {
            BlockKind::LinkDefinition(definition) => {
                (definition.key == key).then_some(&**definition)
            }
            _ => None,
        })
    }

    /// Where a reference link or image with this label leads, with the escapes resolved.
    pub fn destination(&self, label: &str) -> Option<&str> {
        self.labels.get(&label_key(label))?.as_deref()
    }

    /// Finds the footnote that `[^label]` refers to.
    pub fn footnote(&self, label: &str) -> Option<(Section<'_>, &FootnoteDefinition)> {
        let key = footnote_key(label);
        self.defined(&key, |block| match &block.kind {
            BlockKind::FootnoteDefinition(definition) => {
                (definition.key == key).then_some(&**definition)
            }
            _ => None,
        })
    }

    /// The first definition of `key` that `read` accepts, in the sections that define it.
    fn defined<'a, T>(
        &'a self,
        key: &str,
        read: impl Fn(&'a Block) -> Option<&'a T>,
    ) -> Option<(Section<'a>, &'a T)> {
        if !self.labels.contains_key(key) {
            return None;
        }
        self.sections()
            .filter(|section| section.defines(key))
            .find_map(|section| {
                let mut blocks = section.blocks().iter();
                blocks.find_map(|block| section.find_in(block, &read))
            })
    }
}

/// Consecutive top-level blocks, or one top-level list, and the coordinates that their spans use.
#[derive(Clone, Copy, Debug)]
pub struct Section<'a> {
    /// Several when every item of a list has its own.
    slots: &'a [Slot],
    /// Set when the section is only this item of a list.
    item: Option<&'a ListItem>,
}

impl<'a> Section<'a> {
    pub fn blocks(self) -> &'a [Block] {
        match (self.item, self.slots) {
            (Some(item), _) => &item.children,
            (None, [slot]) => &slot.content.blocks,
            (None, slots) => whole_list(slots),
        }
    }

    pub fn range(self) -> Range<usize> {
        let end = self
            .slots
            .last()
            .map_or(self.start(), |slot| Piece { slot }.range().end);
        self.start()..end
    }

    /// The line where the section starts, counted from 0.
    pub fn line(self) -> usize {
        self.slots.first().map_or(0, |slot| slot.line)
    }

    /// Turns a span of this section into a range of the source.
    pub fn resolve(self, span: Span) -> Range<usize> {
        self.start() + span.start()..self.start() + span.end()
    }

    /// The items of a list of this section, each with the section that its spans are relative to.
    pub fn items(self, list: &'a List) -> impl Iterator<Item = (Section<'a>, &'a ListItem)> {
        let slots = match list.items {
            Items::Here(_) => &[],
            Items::InPieces => self.slots,
        };
        let own = list.own_items().iter().map(move |item| (self, item));
        own.chain(slots.iter().flat_map(|slot| {
            let slots = slice::from_ref(slot);
            let lists = slot.content.blocks.iter().filter_map(Block::as_list);
            lists.flat_map(List::own_items).map(move |item| {
                let item_section = Section {
                    slots,
                    item: Some(item),
                };
                (item_section, item)
            })
        }))
    }

    /// The children of a block of this section, each with the section that its spans are relative
    /// to.
    pub fn children(self, block: &'a Block) -> impl Iterator<Item = (Section<'a>, &'a Block)> {
        let (list, others) = match &block.kind {
            BlockKind::List(list) => (Some(list), None),
            _ => (None, Some(block.own_children())),
        };
        let in_items = list
            .into_iter()
            .flat_map(move |list| self.items(list))
            .flat_map(|(section, item)| item.children.iter().map(move |child| (section, child)));
        let others = others.into_iter().flatten().map(move |child| (self, child));
        others.chain(in_items)
    }

    /// Visits every syntax marker in a block of this section, its inline content, its items and its
    /// children, each with the section that its spans are relative to.
    pub fn visit_markers(self, block: &'a Block, visit: &mut impl FnMut(Section<'a>, Marker)) {
        block.visit_markers(&mut |marker| visit(self, marker));
        let lists = block.as_list().into_iter();
        for (section, item) in lists.flat_map(|list| self.items(list)) {
            let owner = item.span;
            for span in std::iter::once(item.marker).chain(item.task.map(|task| task.span)) {
                visit(section, Marker { owner, span });
            }
        }
        for (section, child) in self.children(block) {
            section.visit_markers(child, visit);
        }
    }

    fn start(self) -> usize {
        self.slots.first().map_or(0, |slot| slot.start)
    }

    fn defines(self, key: &str) -> bool {
        self.slots.iter().any(|slot| {
            let mut definitions = slot.content.definitions.iter();
            definitions.any(|definition| *definition.key == *key)
        })
    }

    fn find_in<T>(
        self,
        block: &'a Block,
        read: &impl Fn(&'a Block) -> Option<&'a T>,
    ) -> Option<(Section<'a>, &'a T)> {
        if let Some(found) = read(block) {
            return Some((self, found));
        }
        self.children(block)
            .find_map(|(section, child)| section.find_in(child, read))
    }
}

fn sections(slots: &[Slot]) -> impl DoubleEndedIterator<Item = Section<'_>> {
    slots
        .chunk_by(|_, next| next.continuation.is_some())
        .map(|slots| Section { slots, item: None })
}

/// The list whose items are in `slots`.
fn whole_list(slots: &[Slot]) -> &[Block] {
    let ([first, ..], [.., last]) = (slots, slots) else {
        return &[];
    };
    let (Some(block), Some(list)) = (first.content.blocks.first(), first_list(first)) else {
        return &[];
    };
    let whole = first.list.0.get_or_init(|| {
        let end = Piece { slot: last }.range().end - first.start;
        Box::new(Block {
            span: Span::new(block.span.start(), end),
            kind: BlockKind::List(List {
                kind: list.kind,
                tight: slots.iter().filter_map(first_list).all(|part| part.tight),
                items: Items::InPieces,
            }),
        })
    });
    slice::from_ref(whole)
}

fn first_list(slot: &Slot) -> Option<&List> {
    slot.content.blocks.first()?.as_list()
}

/// A part of the document that is parsed by itself: consecutive top-level blocks, or one item of a
/// top-level list as a list of its own.
///
/// It is for work that must not grow with the length of a list. [`Document::sections`] has whole
/// lists.
#[derive(Clone, Copy, Debug)]
pub struct Piece<'a> {
    slot: &'a Slot,
}

impl<'a> Piece<'a> {
    pub fn blocks(self) -> &'a [Block] {
        &self.slot.content.blocks
    }

    /// Whether the piece is a further item of the list in the piece before it.
    pub fn continues_list(self) -> bool {
        self.slot.continuation.is_some()
    }

    pub fn range(self) -> Range<usize> {
        self.slot.start..self.slot.start + self.slot.content.end()
    }

    /// The line where the piece starts, counted from 0.
    pub fn line(self) -> usize {
        self.slot.line
    }

    /// Turns a span of this piece into a range of the source.
    pub fn resolve(self, span: Span) -> Range<usize> {
        self.slot.start + span.start()..self.slot.start + span.end()
    }

    /// The items of a list of this piece.
    pub fn items(self, list: &'a List) -> &'a [ListItem] {
        list.own_items()
    }

    /// The children of a block of this piece.
    pub fn children(self, block: &'a Block) -> impl Iterator<Item = &'a Block> {
        block.own_children()
    }
}

/// An item of the document with the coordinates that its spans use.
#[derive(Clone, Copy, Debug)]
pub struct Located<'a, T> {
    piece: Piece<'a>,
    line: usize,
    item: &'a T,
}

impl<T> Located<'_, T> {
    pub fn resolve(&self, span: Span) -> Range<usize> {
        self.piece.resolve(span)
    }

    /// The line of the item, counted from 0.
    pub fn line(&self) -> usize {
        self.line
    }
}

impl<T> Deref for Located<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.item
    }
}

/// `^id` and the block that it names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockId {
    pub id: Range<usize>,
    pub target: Range<usize>,
}

fn check_len(source: &str) -> Result<(), Error> {
    if u32::try_from(source.len()).is_err() {
        return Err(Error::SourceTooLarge { len: source.len() });
    }
    Ok(())
}

fn count_lines(text: &str) -> usize {
    memchr_iter(b'\n', text.as_bytes()).count()
}
