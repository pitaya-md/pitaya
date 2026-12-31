use std::ops::Range;

use memchr::{memchr, memchr_iter, memchr2, memmem, memrchr};

use crate::{
    Block, BlockKind, Heading, HeadingMarkers, Inline, InlineKind, Line, Span, Subpath,
    cursor::LineBounds,
    tag,
    task::{self, TaskFields},
    wikilink::{self, SubpathScan},
};

/// A heading of the document outline: a `#` heading that starts its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutlineHeading {
    pub level: u8,
    pub span: Span,
    /// The text without the heading markers. Inline markup stays in it.
    pub text: Span,
}

/// A wikilink as the vault index sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteLink {
    pub span: Span,
    pub is_embed: bool,
    pub target: Span,
    pub subpath: Option<Subpath>,
    pub alias: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub span: Span,
    /// The name without `#`, as the source spells it.
    pub name: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    /// The whole line, without its line ending.
    pub span: Span,
    /// `[ ]` or `[x]`.
    pub marker: Span,
    pub checked: bool,
    pub fields: TaskFields,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BlockId {
    pub(crate) id: Span,
    /// The block that the id names. An id alone in its section names the block before the
    /// section, or before the list that the section is a part of.
    pub(crate) target: Option<Span>,
}

/// An item with its line, counted from the first line of its section.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Entry<T> {
    pub(crate) line: u32,
    pub(crate) item: T,
}

/// What the vault index needs from one section.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Metadata {
    pub(crate) headings: Vec<Entry<OutlineHeading>>,
    pub(crate) links: Vec<Entry<NoteLink>>,
    pub(crate) tags: Vec<Entry<Tag>>,
    pub(crate) tasks: Vec<Entry<Task>>,
    pub(crate) block_ids: Vec<BlockId>,
}

impl Metadata {
    /// `text` is the source of the section.
    ///
    /// Links, tags and tasks come from the lines of the section and not from its blocks, because
    /// the index of the mobile app reads lines. Both apps then index the same text.
    pub(crate) fn extract(text: &str, blocks: &[Block]) -> Self {
        let mut metadata = Self::default();
        let mut code = Code::default();
        let mut lines = LineCounter::new(text);
        for block in blocks.iter().flat_map(Block::parts) {
            if let BlockKind::Heading(heading) = &block.kind
                && let Some(title) = outline_text(text, block.span, heading)
            {
                metadata.headings.push(Entry {
                    line: lines.line_at(block.span.start()),
                    item: OutlineHeading {
                        level: heading.level,
                        span: block.span,
                        text: title,
                    },
                });
            }
        }
        metadata.visit_blocks(text, blocks, None, &mut code);
        metadata.scan_lines(text, &code);
        metadata
    }

    fn visit_blocks(&mut self, text: &str, blocks: &[Block], item: Option<Span>, code: &mut Code) {
        for (index, block) in blocks.iter().enumerate() {
            match &block.kind {
                BlockKind::Code(block_code) if block_code.fence.is_some() => {
                    code.fences.push(block.span);
                }
                BlockKind::Html(lines) => code.visit_lines(text, lines),
                BlockKind::Math(verbatim) | BlockKind::Comment(verbatim) => {
                    code.visit_lines(text, &verbatim.lines);
                }
                _ => {}
            }
            for inline in block.inlines() {
                code.visit(inline);
            }
            let content = match &block.kind {
                BlockKind::Paragraph(content) => content.as_slice(),
                BlockKind::Heading(heading) => &heading.content,
                BlockKind::List(list) => {
                    for item in list.own_items() {
                        self.visit_blocks(text, &item.children, Some(item.span), code);
                    }
                    continue;
                }
                BlockKind::Quote(quote) => {
                    self.visit_blocks(text, &quote.children, None, code);
                    continue;
                }
                BlockKind::FootnoteDefinition(definition) => {
                    self.visit_blocks(text, &definition.children, None, code);
                    continue;
                }
                BlockKind::Conflict(conflict) => {
                    self.visit_blocks(text, &conflict.children, None, code);
                    continue;
                }
                _ => continue,
            };
            let Some(InlineKind::BlockId { id }) = content.last().map(|inline| &inline.kind) else {
                continue;
            };
            let target = if content.len() > 1 {
                Some(item.filter(|_| index == 0).unwrap_or(block.span))
            } else {
                index.checked_sub(1).map(|previous| blocks[previous].span)
            };
            self.block_ids.push(BlockId { id: *id, target });
        }
    }

    fn scan_lines(&mut self, text: &str, code: &Code) {
        let bytes = text.as_bytes();
        let mut from = 0;
        let mut fences = code.fences.iter().peekable();
        let mut lines = LineCounter::new(text);
        while let Some(index) = memchr2(b'[', b'#', &bytes[from..]) {
            let hit = from + index;
            let start = memrchr(b'\n', &bytes[from..hit]).map_or(from, |index| from + index + 1);
            let line = LineBounds::at(text, start);
            from = line.next;
            while fences.next_if(|fence| fence.end() <= line.start).is_some() {}
            if fences.peek().is_some_and(|fence| fence.start() < line.end) {
                continue;
            }
            let line_number = lines.line_at(start);
            if memchr(b'[', &bytes[hit..line.end]).is_some() {
                self.scan_task(line.text(text), start, line_number);
                self.scan_links(text, start..line.end, line_number);
            }
            self.scan_tags(&text[..line.end], start, line_number, code);
        }
    }

    fn scan_task(&mut self, line: &str, start: usize, line_number: u32) {
        let Some(task) = task::parse_line(line).filter(|task| !task.fields.title.is_empty()) else {
            return;
        };
        let marker = start + task.marker;
        self.tasks.push(Entry {
            line: line_number,
            item: Task {
                span: Span::new(start, start + line.len()),
                marker: Span::new(marker, marker + 3),
                checked: task.checked,
                fields: task.fields,
            },
        });
    }

    /// Scans the last line of `text`, which starts at `from`.
    fn scan_tags(&mut self, text: &str, from: usize, line_number: u32, code: &Code) {
        let mut from = from;
        while let Some(index) = memchr(b'#', &text.as_bytes()[from..]) {
            let at = from + index;
            let tag = if code.has_span_at(at) {
                None
            } else {
                tag::scan(text, at, code.ends_at(at))
            };
            from = tag.as_ref().map_or(at + 1, |tag| tag.end);
            if let Some(tag) = tag {
                self.tags.push(Entry {
                    line: line_number,
                    item: Tag {
                        span: Span::new(tag.start, tag.end),
                        name: Span::new(tag.start + 1, tag.end),
                    },
                });
            }
        }
    }

    fn scan_links(&mut self, text: &str, line: Range<usize>, line_number: u32) {
        let bytes = &text.as_bytes()[..line.end];
        let mut from = line.start;
        let mut close = 0;
        while let Some(index) = memmem::find(&bytes[from..], b"[[") {
            let at = from + index;
            from = at + 1;
            if close < at + 2 {
                let Some(index) = memchr(b']', &bytes[at + 2..]) else {
                    return;
                };
                close = at + 2 + index;
            }
            let before = &bytes[line.start..at];
            if before.ends_with(b"@") {
                continue;
            }
            let Some(scan) = wikilink::scan(&text[..line.end], at, close) else {
                continue;
            };
            from = scan.end;
            if scan.target.is_empty() {
                continue;
            }
            let is_embed = before.ends_with(b"!") && !before.ends_with(b"@!");
            let span = |range: Range<usize>| Span::new(range.start, range.end);
            let link = NoteLink {
                span: Span::new(at - usize::from(is_embed), scan.end),
                is_embed,
                target: span(scan.target),
                subpath: scan.subpath.map(|subpath| match subpath {
                    SubpathScan::Heading(range) => Subpath::Heading(span(range)),
                    SubpathScan::Block(range) => Subpath::Block(span(range)),
                }),
                alias: scan.alias.map(span),
            };
            self.links.push(Entry {
                line: line_number,
                item: link,
            });
        }
    }
}

fn outline_text(text: &str, span: Span, heading: &Heading) -> Option<Span> {
    let HeadingMarkers::Atx { closing, .. } = heading.markers else {
        return None;
    };
    let starts_line = span.start() == 0 || text[..span.start()].ends_with('\n');
    let (first, last) = (heading.content.first()?, heading.content.last()?);
    if !starts_line {
        return None;
    }
    let content = first.span.cover(last.span);
    if closing.is_some() {
        return Some(content);
    }
    let title = &text[content.start()..content.end()];
    let open_title = title.trim_end_matches('#').trim_end();
    let len = if open_title.is_empty() {
        title.len()
    } else {
        open_title.len()
    };
    Some(Span::new(content.start(), content.start() + len))
}

/// Counts lines for ascending offsets without rescanning the text.
struct LineCounter<'a> {
    text: &'a str,
    offset: usize,
    line: u32,
}

impl<'a> LineCounter<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            offset: 0,
            line: 0,
        }
    }

    fn line_at(&mut self, offset: usize) -> u32 {
        self.line += memchr_iter(b'\n', &self.text.as_bytes()[self.offset..offset]).count() as u32;
        self.offset = offset;
        self.line
    }
}

#[derive(Clone, Copy)]
struct Fence {
    byte: u8,
    len: usize,
}

impl Fence {
    fn scan(line: &str) -> Option<Self> {
        let line = line.trim_start_matches([' ', '\t']);
        let byte = *line.as_bytes().first()?;
        let len = line.bytes().take_while(|other| *other == byte).count();
        (matches!(byte, b'`' | b'~') && len >= 3).then_some(Self { byte, len })
    }

    fn closes(self, opening: Self) -> bool {
        self.byte == opening.byte && self.len >= opening.len
    }
}

/// Where the code of a section is, in source order.
#[derive(Default)]
struct Code {
    fences: Vec<Span>,
    spans: Vec<Span>,
}

impl Code {
    fn visit(&mut self, inline: &Inline) {
        if matches!(inline.kind, InlineKind::Code(_)) {
            self.spans.push(inline.span);
        }
        for child in inline.kind.children() {
            self.visit(child);
        }
    }

    /// Adds the fences in verbatim lines. The index skips them although they are not blocks.
    fn visit_lines(&mut self, text: &str, lines: &[Line]) {
        let mut open: Option<(Span, Fence)> = None;
        for line in lines {
            let fence = Fence::scan(&text[line.span.start()..line.span.end()]);
            open = match (open, fence) {
                (Some((start, open)), Some(fence)) if fence.closes(open) => {
                    self.fences.push(start.cover(line.span));
                    None
                }
                (None, Some(fence)) => Some((line.span, fence)),
                (open, _) => open,
            };
        }
        if let (Some((start, _)), Some(last)) = (open, lines.last()) {
            self.fences.push(start.cover(last.span));
        }
    }

    fn ends_at(&self, offset: usize) -> bool {
        self.spans
            .binary_search_by_key(&offset, |span| span.end())
            .is_ok()
    }

    fn has_span_at(&self, offset: usize) -> bool {
        let index = self.spans.partition_point(|span| span.end() <= offset);
        self.spans
            .get(index)
            .is_some_and(|span| span.start() <= offset)
    }
}
