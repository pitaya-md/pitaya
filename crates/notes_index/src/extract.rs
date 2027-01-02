use std::{borrow::Cow, collections::BTreeSet, ops::Range};

use json_canvas::Says;
use markdown::{
    Block, BlockKind, Document, Frontmatter, Inline, InlineKind, LinkTarget, List, ListItem,
    NoteLink, Section, Span, Value, WikiLink, WikiLinkKind,
};
use properties::{PropertyMap, database::excerpt};
use rustc_hash::FxHashSet;

use crate::{
    LinkSyntax, Note, Schedule,
    note::{BlockData, HeadingData, LinkData, Position, Slice, SubpathData, TaskData},
    target::split_destination,
};

/// Offsets are 32 bits, and a passage for each link can make the kept text longer than the note.
const LONGEST_NOTE: usize = 64 << 20;
/// In characters, as in the TypeScript apps.
const LONGEST_PASSAGE: usize = 160;
const PASSAGE_BEFORE_LINK: usize = 60;

/// A link with the ranges of its parts.
#[derive(Debug)]
pub(crate) struct SourceLink<'a> {
    pub syntax: LinkSyntax,
    pub is_embed: bool,
    /// Whether the note shows it as a link. In inline code, for example, it is only text, but the
    /// TypeScript apps count it all the same.
    pub is_shown: bool,
    pub range: Range<usize>,
    /// What to replace to make the link lead elsewhere: the target of a wikilink, or the whole
    /// destination of a Markdown link.
    pub target_range: Range<usize>,
    pub target: Cow<'a, str>,
    pub subpath: Option<SourceSubpath<'a>>,
    /// The text after `#` in a wikilink.
    pub subpath_range: Option<Range<usize>>,
    pub alias: Option<Range<usize>>,
}

#[derive(Debug)]
pub(crate) enum SourceSubpath<'a> {
    Heading(Cow<'a, str>),
    Block(Cow<'a, str>),
}

/// Reads what the index keeps. `None` for a note that is too long.
pub(crate) fn read_note(source: &str) -> Option<Note> {
    if source.len() > LONGEST_NOTE {
        return None;
    }
    let document = Document::parse(source).ok()?;
    let mut writer = Writer::new(source);
    let properties = document
        .frontmatter()
        .and_then(|frontmatter| PropertyMap::from_frontmatter(frontmatter).ok())
        .unwrap_or_default();

    let mut links = Vec::new();
    for property in properties_of(document.frontmatter()) {
        visit_strings(&property.value, &mut |text| {
            let position = writer.position(&property.value_range);
            with_property_links(text, |found| {
                for link in found {
                    let passage = passage(text, 0..text.len(), &link.range);
                    let passage = writer.keep(text, passage);
                    let key = writer.push(&property.key);
                    let link = writer.link(text, &link, &passage, position);
                    links.push(LinkData {
                        property: Some(key),
                        ..link
                    });
                }
            });
        });
    }
    let mut last: Option<Kept> = None;
    for link in body_links(&document, source) {
        let position = writer.position(&link.range);
        let shown = passage(source, writer.line.clone(), &link.range);
        let kept = match last.take() {
            Some(last) if last.passage == shown => last,
            _ => writer.keep(source, shown),
        };
        links.push(writer.link(source, &link, &kept, position));
        last = Some(kept);
    }

    let mut writer = writer.rewound();
    let headings = document.headings().map(|heading| HeadingData {
        level: heading.level,
        text: writer.push(&source[heading.resolve(heading.text)]),
        position: writer.position(&heading.resolve(heading.span)),
    });
    let headings = headings.collect();

    let mut writer = writer.rewound();
    let tasks = document.tasks().map(|task| {
        let range = task.resolve(task.span);
        let fields = &task.fields;
        let line = &source[range.clone()];
        let kept = writer.push(line);
        TaskData {
            source: kept,
            title: match line.find(&fields.title) {
                Some(start) => kept.part(start..start + fields.title.len()),
                None => writer.push(&fields.title),
            },
            is_done: task.checked,
            schedule: Schedule {
                due: fields.due,
                time: fields.time,
                reminder: fields.reminder,
                repeat: fields.repeat,
                done: fields.done,
            },
            position: writer.position(&range),
        }
    });
    let tasks = tasks.collect();

    let mut writer = writer.rewound();
    let mut blocks: Vec<_> = document.block_ids().collect();
    blocks.sort_by_key(|block| block.target.start);
    let blocks = blocks.iter().map(|block| {
        let start = block.target.start;
        let position = writer.position(&block.target);
        let shown = passage(source, start..writer.line.end, &(start..start));
        BlockData {
            id: writer.push(&source[block.id.clone()]),
            passage: writer.keep(source, shown).slice,
            position,
        }
    });
    let blocks = blocks.collect();

    let tags = document.tag_names(source);
    let tags = tags.iter().filter(|tag| !tag.is_empty());
    let tags = tags.map(|tag| writer.push(tag)).collect();
    let aliases = document
        .frontmatter()
        .map(|frontmatter| frontmatter.string_list("aliases"))
        .unwrap_or_default();
    let aliases = aliases.iter().map(|alias| alias.trim());
    let aliases = aliases.filter(|alias| !alias.is_empty());
    let aliases = aliases.map(|alias| writer.push(alias)).collect();
    let mentions = mentions(&document, source);
    let mentions = mentions.iter().map(|name| writer.push(name)).collect();
    let body = document.frontmatter().map_or(0, |block| block.range().end);
    let excerpt = writer.push(&excerpt(&source[body..]));
    Some(Note {
        excerpt,
        links: links.into(),
        headings,
        blocks,
        tasks,
        tags,
        aliases,
        mentions,
        properties,
        text: writer.text.into(),
    })
}

pub(crate) fn properties_of(frontmatter: Option<&Frontmatter>) -> &[markdown::Property] {
    frontmatter
        .and_then(|frontmatter| frontmatter.properties().ok())
        .unwrap_or_default()
}

pub(crate) fn visit_strings(value: &Value, visit: &mut impl FnMut(&str)) {
    match value {
        Value::String(text) => visit(text),
        Value::List(items) => items.iter().for_each(|item| visit_strings(item, visit)),
        Value::Map(entries) => entries
            .iter()
            .for_each(|(_, value)| visit_strings(value, visit)),
        Value::Null | Value::Bool(_) | Value::Integer(_) | Value::Float(_) => {}
    }
}

/// The links in the text of a property. Only wikilinks count there.
pub(crate) fn with_property_links<R>(
    text: &str,
    read: impl FnOnce(Vec<SourceLink<'_>>) -> R,
) -> Option<R> {
    if !text.contains("[[") {
        return None;
    }
    let document = Document::parse(text).ok()?;
    let links = wiki_links(&document, text).collect();
    Some(read(links))
}

/// Every link in the body, in source order.
pub(crate) fn body_links<'a>(document: &Document, source: &'a str) -> Vec<SourceLink<'a>> {
    let mut links: Vec<_> = wiki_links(document, source).collect();
    let mut shown = FxHashSet::default();
    visit_document(document, &mut |section, block| {
        if let BlockKind::LinkDefinition(definition) = &block.kind {
            links.extend(destination_link(
                source,
                LinkSyntax::Definition,
                section.resolve(block.span),
                section.resolve(definition.destination),
                section.resolve(definition.label),
            ));
        }
        visit_inlines(block.inlines(), &mut |inline| {
            if let InlineKind::WikiLink(link) = &inline.kind {
                shown.insert(section.resolve(inline.span).start);
                links.extend(own_link(section, inline.span, link, source));
                return;
            }
            let (link, is_embed) = match &inline.kind {
                InlineKind::Link(link) => (link, false),
                InlineKind::Image(link) => (link, true),
                _ => return,
            };
            let LinkTarget::Inline { destination, .. } = link.target else {
                return;
            };
            let range = section.resolve(inline.span);
            let label = section.resolve(link.opening).end..section.resolve(link.closing).start;
            let found = destination_link(
                source,
                LinkSyntax::Markdown,
                range,
                section.resolve(destination),
                label,
            );
            links.extend(found.map(|link| SourceLink { is_embed, ..link }));
        });
    });
    for link in &mut links {
        link.is_shown |= shown.contains(&link.range.start);
    }
    links.sort_by_key(|link| link.range.start);
    links
}

fn wiki_links<'a>(document: &Document, source: &'a str) -> impl Iterator<Item = SourceLink<'a>> {
    document.links().map(move |link| {
        let text = |span| &source[link.resolve(span)];
        let NoteLink {
            span,
            is_embed,
            target,
            subpath,
            alias,
        } = &*link;
        SourceLink {
            syntax: LinkSyntax::Wiki,
            is_embed: *is_embed,
            is_shown: false,
            range: link.resolve(*span),
            target_range: link.resolve(*target),
            target: Cow::Borrowed(text(*target)),
            subpath: subpath.map(|subpath| match subpath {
                markdown::Subpath::Heading(span) => SourceSubpath::Heading(text(span).into()),
                markdown::Subpath::Block(span) => SourceSubpath::Block(text(span).into()),
            }),
            subpath_range: subpath.map(|subpath| match subpath {
                markdown::Subpath::Heading(span) | markdown::Subpath::Block(span) => {
                    link.resolve(span)
                }
            }),
            alias: alias.map(|alias| link.resolve(alias)),
        }
    })
}

/// `[[#Heading]]`, which has no target.
fn own_link<'a>(
    section: Section<'_>,
    span: Span,
    link: &WikiLink,
    source: &'a str,
) -> Option<SourceLink<'a>> {
    let text = |span| Cow::Borrowed(&source[section.resolve(span)]);
    let (subpath, subpath_span) = match link.subpath? {
        markdown::Subpath::Heading(span) => (SourceSubpath::Heading(text(span)), span),
        markdown::Subpath::Block(span) => (SourceSubpath::Block(text(span)), span),
    };
    let target = section.resolve(link.target);
    let is_own = link.kind != WikiLinkKind::Mention && target.is_empty();
    is_own.then(|| SourceLink {
        syntax: LinkSyntax::Wiki,
        is_embed: link.kind == WikiLinkKind::Embed,
        is_shown: true,
        range: section.resolve(span),
        target_range: target,
        target: Cow::Borrowed(""),
        subpath: Some(subpath),
        subpath_range: Some(section.resolve(subpath_span)),
        alias: link.alias.map(|alias| section.resolve(alias)),
    })
}

fn destination_link(
    source: &str,
    syntax: LinkSyntax,
    range: Range<usize>,
    destination: Range<usize>,
    alias: Range<usize>,
) -> Option<SourceLink<'static>> {
    let unescaped = markdown::unescape(&source[destination.clone()]);
    let (target, fragment) = split_destination(&unescaped)?;
    let subpath = fragment.map(|fragment| {
        let text = percent_encoding::percent_decode_str(fragment).decode_utf8_lossy();
        match text.strip_prefix('^') {
            Some(id) => SourceSubpath::Block(Cow::Owned(id.to_owned())),
            None => SourceSubpath::Heading(Cow::Owned(text.into_owned())),
        }
    });
    Some(SourceLink {
        syntax,
        is_embed: false,
        is_shown: true,
        range,
        target_range: destination,
        target: Cow::Owned(target.into_owned()),
        subpath,
        subpath_range: None,
        alias: Some(alias).filter(|alias| !alias.is_empty()),
    })
}

/// Reads the links of a canvas: those in the text of its cards, and the files that it shows.
/// `None` when it is not valid or too long.
pub(crate) fn read_canvas(source: &str) -> Option<Note> {
    if source.len() > LONGEST_NOTE {
        return None;
    }
    let cards = json_canvas::cards(source);
    let cards = cards.inspect_err(|error| log::debug!("no links of a canvas: {error}"));
    let mut writer = Writer::new(source);
    let mut links = Vec::new();
    for (place, card) in cards.ok()?.iter().enumerate() {
        let position = Position {
            line: place as u32,
            start: card.range.start as u32,
            end: card.range.end as u32,
        };
        match &card.says {
            Says::Text(text) => {
                let text = text.text.as_str();
                let Ok(document) = Document::parse(text) else {
                    continue;
                };
                for link in body_links(&document, text) {
                    let start = text[..link.range.start]
                        .rfind('\n')
                        .map_or(0, |end| end + 1);
                    let line = start..line_end(text, start);
                    let kept = writer.keep(text, passage(text, line, &link.range));
                    links.push(writer.link(text, &link, &kept, position));
                }
            }
            Says::File { path, subpath } => {
                let subpath = subpath.as_ref().and_then(|text| card_subpath(&text.text));
                links.push(writer.card(&path.text, subpath.as_ref(), position));
            }
            Says::Group {
                background: Some(path),
                ..
            } => links.push(writer.card(&path.text, None, position)),
            Says::Group { .. } | Says::Link(_) => {}
        }
    }
    Some(Note {
        text: writer.text.into(),
        links: links.into(),
        ..Note::default()
    })
}

/// What a card names after the `#` of its `subpath`.
pub(crate) fn card_subpath(text: &str) -> Option<SourceSubpath<'_>> {
    let text = text.strip_prefix('#').filter(|text| !text.is_empty())?;
    Some(match text.strip_prefix('^') {
        Some(id) => SourceSubpath::Block(Cow::Borrowed(id)),
        None => SourceSubpath::Heading(Cow::Borrowed(text)),
    })
}

fn mentions<'a>(document: &Document, source: &'a str) -> BTreeSet<&'a str> {
    let mut names = BTreeSet::new();
    if !source.contains("@[[") {
        return names;
    }
    visit_document(document, &mut |section, block| {
        visit_inlines(block.inlines(), &mut |inline| {
            if let InlineKind::WikiLink(link) = &inline.kind
                && link.kind == WikiLinkKind::Mention
            {
                let name = section.resolve(link.opening).end..section.resolve(link.closing).start;
                names.insert(source[name].trim());
            }
        });
    });
    names.remove("");
    names
}

fn visit_document(document: &Document, visit: &mut impl FnMut(Section<'_>, &Block)) {
    for section in document.sections() {
        for block in section.blocks() {
            visit_block(section, block, visit);
        }
    }
}

fn visit_block(section: Section<'_>, block: &Block, visit: &mut impl FnMut(Section<'_>, &Block)) {
    visit(section, block);
    for (section, child) in section.children(block) {
        visit_block(section, child, visit);
    }
}

/// Visits the items of a list and of the lists in them.
pub(crate) fn visit_items(
    section: Section<'_>,
    list: &List,
    visit: &mut impl FnMut(Section<'_>, &ListItem),
) {
    for (section, item) in section.items(list) {
        visit(section, item);
        for block in &item.children {
            if let BlockKind::List(list) = &block.kind {
                visit_items(section, list, visit);
            }
        }
    }
}

fn visit_inlines<'a>(
    inlines: impl IntoIterator<Item = &'a Inline>,
    visit: &mut impl FnMut(&'a Inline),
) {
    for inline in inlines {
        visit(inline);
        visit_inlines(inline.kind.children(), visit);
    }
}

/// The part of a line to show for a link.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Passage {
    range: Range<usize>,
    is_cut_before: bool,
    is_cut_after: bool,
}

/// All of the line, or the text around the link in a long line.
fn passage(text: &str, line: Range<usize>, link: &Range<usize>) -> Passage {
    let trimmed = text[line.clone()].trim_start();
    let start = line.end - trimmed.len();
    let end = start + trimmed.trim_end().len();
    let after = |from: usize, count: usize| {
        let next = text[from..end].char_indices().nth(count);
        next.map_or(end, |(index, _)| from + index)
    };
    let shown = |from: usize| {
        let to = after(from, LONGEST_PASSAGE);
        Passage {
            range: from..to,
            is_cut_before: from > start,
            is_cut_after: to < end,
        }
    };
    if after(start, LONGEST_PASSAGE) == end || link.start < start {
        return shown(start);
    }
    let before = text[start..link.start].char_indices();
    let from = before
        .rev()
        .nth(PASSAGE_BEFORE_LINK - 1)
        .map_or(start, |(index, _)| start + index);
    shown(from)
}

/// Collects the texts of a note and turns ascending offsets into lines.
struct Writer<'a> {
    source: &'a str,
    text: String,
    line_number: usize,
    line: Range<usize>,
}

/// A passage in the kept text.
struct Kept {
    passage: Passage,
    /// Where its first character is.
    start: usize,
    /// All of it, with marks where it leaves something out.
    slice: Slice,
}

impl Kept {
    fn find(&self, range: &Range<usize>) -> Option<Slice> {
        let shown = &self.passage.range;
        let is_shown = shown.start <= range.start && range.end <= shown.end;
        is_shown.then(|| {
            let start = self.start + (range.start - shown.start);
            slice(start..start + range.len())
        })
    }
}

impl<'a> Writer<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            text: String::new(),
            line_number: 0,
            line: 0..line_end(source, 0),
        }
    }

    /// Goes back to the first line and keeps the texts.
    fn rewound(self) -> Self {
        Self {
            text: self.text,
            ..Self::new(self.source)
        }
    }

    fn push(&mut self, text: &str) -> Slice {
        let start = self.text.len();
        self.text.push_str(text);
        slice(start..self.text.len())
    }

    fn keep(&mut self, text: &str, passage: Passage) -> Kept {
        let first = self.text.len();
        if passage.is_cut_before {
            self.text.push('…');
        }
        let start = self.text.len();
        self.text.push_str(&text[passage.range.clone()]);
        if passage.is_cut_after {
            self.text.push('…');
        }
        Kept {
            slice: slice(first..self.text.len()),
            passage,
            start,
        }
    }

    /// The file of a card.
    fn card(
        &mut self,
        path: &str,
        subpath: Option<&SourceSubpath<'_>>,
        position: Position,
    ) -> LinkData {
        let target = self.push(path);
        LinkData {
            syntax: LinkSyntax::Card,
            is_embed: true,
            property: None,
            target,
            subpath: subpath.map(|subpath| self.subpath(subpath)),
            alias: None,
            passage: target,
            position,
        }
    }

    fn subpath(&mut self, subpath: &SourceSubpath<'_>) -> SubpathData {
        match subpath {
            SourceSubpath::Heading(text) => SubpathData::Heading(self.push(text)),
            SourceSubpath::Block(id) => SubpathData::Block(self.push(id)),
        }
    }

    fn link(
        &mut self,
        text: &str,
        link: &SourceLink<'_>,
        passage: &Kept,
        position: Position,
    ) -> LinkData {
        let mut keep = |range: &Range<usize>| {
            let kept = passage.find(range);
            kept.unwrap_or_else(|| self.push(&text[range.clone()]))
        };
        let alias = link.alias.as_ref().map(&mut keep);
        let target = if *link.target == text[link.target_range.clone()] {
            keep(&link.target_range)
        } else {
            self.push(&link.target)
        };
        LinkData {
            syntax: link.syntax,
            is_embed: link.is_embed,
            property: None,
            target,
            subpath: link.subpath.as_ref().map(|subpath| self.subpath(subpath)),
            alias,
            passage: passage.slice,
            position,
        }
    }

    fn position(&mut self, range: &Range<usize>) -> Position {
        while range.start > self.line.end && self.line.end < self.source.len() {
            let start = self.line.end + 1;
            self.line = start..line_end(self.source, start);
            self.line_number += 1;
        }
        Position {
            line: self.line_number as u32,
            start: range.start as u32,
            end: range.end as u32,
        }
    }
}

fn line_end(text: &str, from: usize) -> usize {
    text[from..]
        .find('\n')
        .map_or(text.len(), |index| from + index)
}

fn slice(range: Range<usize>) -> Slice {
    Slice {
        start: range.start as u32,
        end: range.end as u32,
    }
}
