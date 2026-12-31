use memchr::memmem;
use rustc_hash::FxHashSet;

use crate::{
    Block, BlockKind, Callout, CodeBlock, Conflict, Fence, FencedText, Fold, FootnoteDefinition,
    Heading, HeadingMarkers, Inline, Line, LinkDefinition, List, ListItem, ListKind, Quote, Span,
    Table, TaskMarker,
    block::Items,
    chars::trim_blanks_end,
    conflict::{CLOSING, OPENING, SEPARATOR},
    cursor::{Cursor, Indent, LineBounds},
    html::BlockEnd,
    inline_parser::{self, Content, References, Segment},
    link::{Definition, Labels, footnote_key, label_key, scan_definition, scan_label, unescape},
    metadata::Metadata,
    table,
};

/// Deeper containers stay plain text, which bounds every recursive walk over the tree.
const MAX_CONTAINERS: usize = 200;
const CODE_INDENT: usize = 4;
const FOOTNOTE_INDENT: usize = 4;
const FRONTMATTER_FENCE: &str = "---";

/// Consecutive blocks, or one item of a top-level list, that parse the same on their own as they
/// do in the document.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SectionContent {
    pub(crate) blocks: Vec<Block>,
    pub(crate) metadata: Metadata,
    pub(crate) definitions: Box<[Definition]>,
    /// Sorted keys of the definitions that this section asked for.
    pub(crate) lookups: Box<[Box<str>]>,
    /// The delimiters that open a block here and have no closing line in the document.
    pub(crate) unclosed: Delimiters,
}

impl SectionContent {
    /// The end of the last block, relative to the section.
    pub(crate) fn end(&self) -> usize {
        self.blocks.last().map_or(0, |block| block.span.end())
    }
}

/// A delimiter whose block exists only when a later line closes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Delimiter {
    Dollars,
    Brackets,
    Percents,
    Conflict,
}

impl Delimiter {
    const ALL: [Self; 4] = [
        Self::Dollars,
        Self::Brackets,
        Self::Percents,
        Self::Conflict,
    ];

    fn closer(self) -> &'static str {
        match self {
            Self::Dollars => "$$",
            Self::Brackets => "\\]",
            Self::Percents => "%%",
            Self::Conflict => CLOSING,
        }
    }

    fn is_closed_by(self, line: &str) -> bool {
        match self {
            Self::Dollars | Self::Brackets => line.trim() == self.closer(),
            Self::Percents => line.trim_end().ends_with(self.closer()),
            Self::Conflict => line == self.closer(),
        }
    }

    /// Finds the first line at or after `from` that closes this delimiter.
    fn find_closing_line(self, source: &str, from: usize) -> Option<LineBounds> {
        let closer = self.closer().as_bytes();
        let mut from = from;
        loop {
            let found = from + memmem::find(&source.as_bytes()[from..], closer)?;
            let start = memchr::memrchr(b'\n', &source.as_bytes()[from..found])
                .map_or(from, |index| from + index + 1);
            let line = LineBounds::at(source, start);
            if self.is_closed_by(line.text(source)) {
                return Some(line);
            }
            if line.next == source.len() {
                return None;
            }
            from = line.next;
        }
    }
}

/// A set of delimiters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Delimiters(u8);

impl Delimiters {
    fn insert(&mut self, delimiter: Delimiter) {
        self.0 |= 1 << delimiter as u8;
    }

    fn contains(self, delimiter: Delimiter) -> bool {
        self.0 & (1 << delimiter as u8) != 0
    }

    pub(crate) fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) fn intersects(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    /// Keeps the delimiters that a line of `text` closes.
    pub(crate) fn closed_in(self, text: &str) -> Self {
        let mut closed = Self::default();
        for delimiter in Delimiter::ALL {
            if self.contains(delimiter) && delimiter.find_closing_line(text, 0).is_some() {
                closed.insert(delimiter);
            }
        }
        closed
    }
}

/// How the first item of a section goes on from the list of the section before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Continuation {
    /// A blank line separates the item from the previous one.
    after_blank: bool,
}

pub(crate) struct ParsedSection {
    /// The start of the first line that the section did not consume.
    pub(crate) next: usize,
    /// Present when that line starts another item of the list in this section.
    pub(crate) continuation: Option<Continuation>,
    pub(crate) content: SectionContent,
}

/// Splits a source into sections.
pub(crate) struct SectionParser<'a> {
    source: &'a str,
    labels: &'a Labels,
    /// The delimiters that no line after the current position closes.
    missing_closers: Delimiters,
}

impl<'a> SectionParser<'a> {
    pub(crate) fn new(source: &'a str, labels: &'a Labels) -> Self {
        Self {
            source,
            labels,
            missing_closers: Delimiters::default(),
        }
    }

    /// Returns the start of the first line with content at or after `position`, which must be the
    /// start of a line.
    pub(crate) fn skip_blank_lines(&self, position: usize) -> Option<usize> {
        let mut start = position;
        while start < self.source.len() {
            let line = LineBounds::at(self.source, start);
            if !Cursor::new(self.source, &line).is_blank() {
                return Some(start);
            }
            start = line.next;
        }
        None
    }

    /// Parses the section that starts at `start`, a line with content where no block is open but
    /// the list that `continuation` goes on with.
    pub(crate) fn parse(
        &mut self,
        start: usize,
        continuation: Option<Continuation>,
    ) -> ParsedSection {
        let mut builder = Builder {
            source: self.source,
            base: start,
            references: References {
                labels: self.labels,
                lookups: FxHashSet::default(),
            },
            definitions: Vec::new(),
            containers: vec![Container::new(ContainerKind::Root, start, start)],
            leaf: None,
            continuation,
            after_blank: false,
            unclosed: Delimiters::default(),
            missing_closers: &mut self.missing_closers,
        };
        let mut next = start;
        let mut continuation = None;
        while next < self.source.len() {
            match builder.add_line(next) {
                Ok(position) => next = position,
                Err(end) => {
                    continuation = end.continuation;
                    break;
                }
            }
        }
        ParsedSection {
            next,
            continuation,
            content: builder.finish(),
        }
    }
}

/// The current line starts a new top-level block or another item of a top-level list, so it belongs
/// to the next section.
struct SectionEnd {
    continuation: Option<Continuation>,
}

struct Container {
    kind: ContainerKind,
    start: usize,
    end: usize,
    children: Vec<Block>,
    /// A blank line separates two children.
    loose: bool,
    /// Per delimiter, the position up to which this container has no closing line.
    unclosed_until: [usize; 4],
}

enum ContainerKind {
    Root,
    Quote {
        markers: Vec<Span>,
        callout: Option<Callout>,
    },
    List {
        kind: ListKind,
        delimiter: u8,
        items: Vec<ListItem>,
    },
    Item {
        marker: Span,
        task: Option<TaskMarker>,
        content_indent: usize,
    },
    Footnote {
        marker: Span,
        label: Span,
        key: Box<str>,
    },
    Conflict {
        opening: Span,
        separator: Option<Span>,
        closing: Span,
    },
}

impl Container {
    fn new(kind: ContainerKind, start: usize, end: usize) -> Self {
        Self {
            kind,
            start,
            end,
            children: Vec::new(),
            loose: false,
            unclosed_until: [0; 4],
        }
    }
}

enum Leaf {
    /// The lines include their line endings. A callout or task marker can leave them empty.
    Paragraph(Vec<Segment>),
    Fence {
        start: usize,
        end: usize,
        byte: u8,
        len: usize,
        indent: usize,
        opening: Span,
        info: Span,
        closing: Option<Span>,
        lines: Vec<Line>,
    },
    IndentedCode {
        start: usize,
        lines: Vec<Line>,
        /// Blank lines that belong to the code only when more code follows.
        blanks: Vec<Line>,
    },
    Html {
        start: usize,
        end: usize,
        until: BlockEnd,
        lines: Vec<Line>,
    },
    Table {
        start: usize,
        end: usize,
        table: Box<Table>,
    },
}

struct Builder<'a, 'p> {
    source: &'a str,
    base: usize,
    references: References<'a>,
    definitions: Vec<Definition>,
    /// The open containers, from the section root to the innermost.
    containers: Vec<Container>,
    leaf: Option<Leaf>,
    /// Set until the list that the section goes on with is open.
    continuation: Option<Continuation>,
    /// The previous line was blank and could make a list loose.
    after_blank: bool,
    unclosed: Delimiters,
    missing_closers: &'p mut Delimiters,
}

/// What a line start turned out to be.
enum Start {
    Nothing,
    Container,
    /// A leaf that consumed input up to this line start.
    Leaf(usize),
}

impl<'a> Builder<'a, '_> {
    fn finish(mut self) -> SectionContent {
        self.close_leaf();
        self.close_containers(1);
        let blocks = std::mem::take(&mut self.containers[0].children);
        let end = self.base + blocks.last().map_or(0, |block| block.span.end());
        let last_line = LineBounds::at(self.source, end);
        let text = &self.source[self.base..last_line.end];
        let mut lookups: Vec<_> = self.references.lookups.into_iter().collect();
        lookups.sort_unstable();
        SectionContent {
            metadata: Metadata::extract(text, &blocks),
            blocks,
            definitions: self.definitions.into(),
            lookups: lookups.into(),
            unclosed: self.unclosed,
        }
    }

    fn span(&self, start: usize, end: usize) -> Span {
        Span::new(start - self.base, end - self.base)
    }

    /// Consumes the line at `start`, or more lines when it opens a delimited block, and returns
    /// the start of the next one.
    fn add_line(&mut self, start: usize) -> Result<usize, SectionEnd> {
        let line = LineBounds::at(self.source, start);
        let mut markers = Vec::new();
        let (mut depth, mut cursor) =
            self.match_containers(&line, self.containers.len(), &mut markers);
        if depth == 1
            && let Some(next) = self.add_conflict_marker(&line)
        {
            return Ok(next);
        }
        self.add_quote_markers(markers);
        if let Some(next) = self.start_conflict(depth, &line)? {
            return Ok(next);
        }
        if depth == self.containers.len() && self.continue_leaf(&mut cursor, &line) {
            return Ok(line.next);
        }

        let mut opened = false;
        loop {
            let indent = cursor.indent();
            if indent.position == cursor.end {
                break;
            }
            match self.start_block(&mut depth, &mut cursor, indent, &line)? {
                Start::Nothing => break,
                Start::Container => {
                    depth = self.containers.len();
                    opened = true;
                }
                Start::Leaf(next) => {
                    self.after_blank = false;
                    return Ok(next);
                }
            }
        }

        if cursor.is_blank() {
            self.close_containers(depth);
            if matches!(self.leaf, Some(Leaf::Paragraph(_) | Leaf::Table { .. })) {
                self.close_leaf();
            }
            self.after_blank =
                !opened && !matches!(self.innermost().kind, ContainerKind::Quote { .. });
            return Ok(line.next);
        }
        self.add_text(depth, cursor, &line)?;
        self.after_blank = false;
        Ok(line.next)
    }

    /// Opens a conflict, whose lines count wherever they are but in code and HTML that goes on.
    /// Returns the start of the next line.
    fn start_conflict(
        &mut self,
        depth: usize,
        line: &LineBounds,
    ) -> Result<Option<usize>, SectionEnd> {
        let is_verbatim = depth == self.containers.len()
            && match &self.leaf {
                Some(Leaf::Fence { .. }) => true,
                Some(Leaf::Html { until, .. }) => *until != BlockEnd::BlankLine,
                _ => false,
            };
        let is_inside = self
            .containers
            .get(1)
            .is_some_and(|container| matches!(container.kind, ContainerKind::Conflict { .. }));
        if is_verbatim || is_inside || line.text(self.source) != OPENING {
            return Ok(None);
        }
        let delimiter = Delimiter::Conflict;
        let closing = match self.missing_closers.contains(delimiter) {
            true => None,
            false => delimiter.find_closing_line(self.source, line.next),
        };
        let Some(closing) = closing else {
            self.missing_closers.insert(delimiter);
            self.unclosed.insert(delimiter);
            return Ok(None);
        };
        self.begin(&mut 1, None)?;
        let kind = ContainerKind::Conflict {
            opening: self.span(line.start, line.end),
            separator: None,
            closing: self.span(closing.start, closing.end),
        };
        self.containers
            .push(Container::new(kind, line.start, line.end));
        Ok(Some(self.add_side_frontmatter(line.next)))
    }

    /// Adds the line in the middle or at the end of the open conflict. Returns the start of the
    /// next line.
    fn add_conflict_marker(&mut self, line: &LineBounds) -> Option<usize> {
        let marker = self.span(line.start, line.end);
        let container = self.containers.get_mut(1)?;
        let ContainerKind::Conflict { separator, .. } = &mut container.kind else {
            return None;
        };
        let ends = line.text(self.source) == CLOSING;
        if !ends {
            *separator = Some(marker);
        }
        self.after_blank = false;
        self.close_containers(2);
        self.close_leaf();
        self.innermost().end = line.end;
        if ends {
            self.close_containers(1);
            return Some(line.next);
        }
        Some(self.add_side_frontmatter(line.next))
    }

    /// A version of a whole note starts with its properties, which are no Markdown.
    fn add_side_frontmatter(&mut self, start: usize) -> usize {
        let first = LineBounds::at(self.source, start);
        if first.text(self.source) != FRONTMATTER_FENCE {
            return start;
        }
        let mut lines = vec![first];
        let mut next = first.next;
        while next < self.source.len() {
            let line = LineBounds::at(self.source, next);
            let text = line.text(self.source);
            if [SEPARATOR, CLOSING].contains(&text) {
                break;
            }
            lines.push(line);
            next = line.next;
            if text == FRONTMATTER_FENCE {
                let line = |line: &LineBounds| Line {
                    padding: 0,
                    span: self.span(line.start, line.end),
                };
                let lines: Vec<_> = lines.iter().map(line).collect();
                let end = self.base + lines[lines.len() - 1].span.end();
                let code = CodeBlock { fence: None, lines };
                self.push_block(start, end, BlockKind::Code(code));
                return next;
            }
        }
        start
    }

    fn innermost(&mut self) -> &mut Container {
        let last = self.containers.len() - 1;
        &mut self.containers[last]
    }

    /// Matches the line against the first `limit` open containers. Returns how many continue and
    /// the position after their markers.
    fn match_containers(
        &self,
        line: &LineBounds,
        limit: usize,
        markers: &mut Vec<(usize, Span)>,
    ) -> (usize, Cursor<'a>) {
        let mut cursor = Cursor::new(self.source, line);
        for (index, container) in self.containers[..limit].iter().enumerate() {
            let continues = match container.kind {
                ContainerKind::Root | ContainerKind::List { .. } => true,
                ContainerKind::Conflict { separator, .. } => {
                    let text = line.text(self.source);
                    text != CLOSING && (text != SEPARATOR || separator.is_some())
                }
                ContainerKind::Quote { .. } => match self.skip_quote_marker(&mut cursor) {
                    Some(marker) => {
                        markers.push((index, marker));
                        true
                    }
                    None => false,
                },
                ContainerKind::Item { content_indent, .. } => {
                    let is_empty = index + 1 == self.containers.len()
                        && container.children.is_empty()
                        && self.leaf.is_none();
                    skip_indent_or_blank(&mut cursor, content_indent, !is_empty)
                }
                ContainerKind::Footnote { .. } => {
                    skip_indent_or_blank(&mut cursor, FOOTNOTE_INDENT, true)
                }
            };
            if !continues {
                return (index, cursor);
            }
        }
        (limit, cursor)
    }

    fn skip_quote_marker(&self, cursor: &mut Cursor) -> Option<Span> {
        let indent = cursor.indent();
        if indent.columns >= CODE_INDENT
            || !self.source[indent.position..cursor.end].starts_with('>')
        {
            return None;
        }
        cursor.skip_indent();
        cursor.skip_marker(1);
        cursor.skip_columns(1);
        Some(self.span(indent.position, cursor.position.max(indent.position + 1)))
    }

    fn add_quote_markers(&mut self, markers: Vec<(usize, Span)>) {
        for (index, marker) in markers {
            let container = &mut self.containers[index];
            container.end = container.end.max(self.base + marker.end());
            if let ContainerKind::Quote { markers, .. } = &mut container.kind {
                markers.push(marker);
            }
        }
    }

    /// Adds the line to the open leaf when the leaf takes it without looking for block starts.
    fn continue_leaf(&mut self, cursor: &mut Cursor, line: &LineBounds) -> bool {
        let base = self.base;
        let indent = cursor.indent();
        match &mut self.leaf {
            Some(Leaf::Fence {
                end,
                byte,
                len,
                indent: fence_indent,
                closing,
                lines,
                ..
            }) => {
                self.after_blank = false;
                *end = line.end;
                let text = trim_blanks_end(&self.source[indent.position..line.end]);
                let closes = indent.columns < CODE_INDENT
                    && text.len() >= *len
                    && text.bytes().all(|b| b == *byte);
                if closes {
                    *end = indent.position + text.len();
                    *closing = Some(Span::new(indent.position - base, *end - base));
                    self.close_leaf();
                } else {
                    cursor.skip_columns(*fence_indent);
                    lines.push(cursor.line(base));
                }
                true
            }
            Some(Leaf::Html {
                end, until, lines, ..
            }) => {
                let blank = indent.position == line.end;
                if blank && *until == BlockEnd::BlankLine {
                    self.close_leaf();
                    return false;
                }
                self.after_blank = false;
                *end = line.end;
                lines.push(cursor.line(base));
                if until.ends_with(cursor.text()) {
                    self.close_leaf();
                }
                true
            }
            Some(Leaf::IndentedCode { lines, blanks, .. }) => {
                if indent.position == line.end {
                    cursor.skip_columns(CODE_INDENT);
                    blanks.push(cursor.line(base));
                    self.after_blank = true;
                    return true;
                }
                if indent.columns < CODE_INDENT {
                    return false;
                }
                self.after_blank = false;
                cursor.skip_columns(CODE_INDENT);
                lines.append(blanks);
                lines.push(cursor.line(base));
                true
            }
            Some(Leaf::Paragraph(_) | Leaf::Table { .. }) | None => false,
        }
    }

    /// Prepares to open a block inside the first `depth` containers. Closes everything deeper.
    fn begin(&mut self, depth: &mut usize, list_delimiter: Option<u8>) -> Result<(), SectionEnd> {
        *depth = self.block_depth(*depth, list_delimiter);
        if *depth == 2 && matches!(self.containers[1].kind, ContainerKind::List { .. }) {
            return Err(SectionEnd {
                continuation: Some(Continuation {
                    after_blank: self.after_blank,
                }),
            });
        }
        let is_fresh = self.containers.len() == 1
            && self.leaf.is_none()
            && self.containers[0].children.is_empty();
        if *depth == 1 && !is_fresh {
            return Err(SectionEnd { continuation: None });
        }
        self.close_leaf();
        self.close_containers(*depth);
        if std::mem::take(&mut self.after_blank) {
            let container = self.innermost();
            container.loose |= match &container.kind {
                ContainerKind::Item { .. } => !container.children.is_empty(),
                ContainerKind::List { .. } => true,
                _ => false,
            };
        }
        Ok(())
    }

    /// A list holds only its own items, so any other block goes to the parent of the list.
    fn block_depth(&self, depth: usize, list_delimiter: Option<u8>) -> usize {
        match self.containers[depth - 1].kind {
            ContainerKind::List { delimiter, .. } if list_delimiter != Some(delimiter) => depth - 1,
            _ => depth,
        }
    }

    fn start_block(
        &mut self,
        depth: &mut usize,
        cursor: &mut Cursor<'a>,
        indent: Indent,
        line: &LineBounds,
    ) -> Result<Start, SectionEnd> {
        let in_paragraph = matches!(self.leaf, Some(Leaf::Paragraph(_)));
        let interrupts = in_paragraph && *depth == self.containers.len();
        if indent.columns >= CODE_INDENT {
            if in_paragraph {
                return Ok(Start::Nothing);
            }
            self.begin(depth, None)?;
            cursor.skip_columns(CODE_INDENT);
            let line_content = cursor.line(self.base);
            self.leaf = Some(Leaf::IndentedCode {
                start: self.base + line_content.span.start(),
                lines: vec![line_content],
                blanks: Vec::new(),
            });
            return Ok(Start::Leaf(line.next));
        }

        let start = indent.position;
        let text = &self.source[start..line.end];
        let first = text.as_bytes()[0];
        if matches!(first, b'$' | b'\\' | b'%') {
            let next = self.start_delimited(depth, start, line)?;
            return Ok(next.map_or(Start::Nothing, Start::Leaf));
        }
        let is_leaf = match first {
            b'#' => self.start_heading(depth, start, text)?,
            b'`' | b'~' => self.start_fence(depth, indent, text)?,
            b'<' => self.start_html(depth, cursor, text, in_paragraph)?,
            b'=' | b'-' if interrupts && self.start_setext_heading(start, text) => true,
            b'*' | b'-' | b'_' if is_thematic_break(text) => {
                self.begin(depth, None)?;
                let end = start + trim_blanks_end(text).len();
                self.push_block(start, end, BlockKind::ThematicBreak);
                true
            }
            _ => false,
        };
        if is_leaf {
            return Ok(Start::Leaf(line.next));
        }
        if self.containers.len() < MAX_CONTAINERS {
            let started = match first {
                b'>' => self.start_quote(depth, cursor)?,
                b'[' => self.start_footnote(depth, cursor, start, text)?,
                b'*' | b'-' | b'+' | b'0'..=b'9' => {
                    self.start_item(depth, cursor, indent, line, interrupts)?
                }
                _ => Start::Nothing,
            };
            if !matches!(started, Start::Nothing) {
                return Ok(started);
            }
        }
        if interrupts && self.start_table(start, text) {
            return Ok(Start::Leaf(line.next));
        }
        Ok(Start::Nothing)
    }

    fn start_heading(
        &mut self,
        depth: &mut usize,
        start: usize,
        text: &str,
    ) -> Result<bool, SectionEnd> {
        let level = text.bytes().take_while(|byte| *byte == b'#').count();
        let rest = &text[level..];
        if level > 6 || !(rest.is_empty() || rest.starts_with([' ', '\t'])) {
            return Ok(false);
        }
        self.begin(depth, None)?;
        let end = start + trim_blanks_end(text).len();
        let content_start =
            (start + text.len() - rest.trim_start_matches([' ', '\t']).len()).min(end);
        let content = &self.source[content_start..end];
        let before_closing = content.trim_end_matches('#');
        let has_closing = before_closing.len() < content.len()
            && (before_closing.is_empty() || before_closing.ends_with([' ', '\t']));
        let content_end = if has_closing {
            content_start + trim_blanks_end(before_closing).len()
        } else {
            end
        };
        let markers = HeadingMarkers::Atx {
            opening: self.span(start, content_start),
            closing: has_closing.then(|| self.span(content_end, end)),
        };
        let content = self.parse_line(content_start, content_end);
        self.push_block(
            start,
            end,
            BlockKind::Heading(Heading {
                level: level as u8,
                markers,
                content,
            }),
        );
        Ok(true)
    }

    fn start_setext_heading(&mut self, start: usize, text: &str) -> bool {
        let underline = trim_blanks_end(text);
        let byte = underline.as_bytes()[0];
        let is_empty_item = underline == "-" && text.len() > underline.len();
        if is_empty_item || !underline.bytes().all(|b| b == byte) {
            return false;
        }
        self.take_definitions();
        let Some(Leaf::Paragraph(lines)) = &mut self.leaf else {
            return false;
        };
        if lines.is_empty() {
            return false;
        }
        let lines = std::mem::take(lines);
        self.leaf = None;
        let (content, _) = self.parse_lines(&lines);
        let end = start + underline.len();
        self.push_block(
            lines[0].start,
            end,
            BlockKind::Heading(Heading {
                level: if byte == b'=' { 1 } else { 2 },
                markers: HeadingMarkers::Setext {
                    underline: self.span(start, end),
                },
                content,
            }),
        );
        true
    }

    fn start_fence(
        &mut self,
        depth: &mut usize,
        indent: Indent,
        text: &str,
    ) -> Result<bool, SectionEnd> {
        let byte = text.as_bytes()[0];
        let len = text.bytes().take_while(|b| *b == byte).count();
        let info = &text[len..];
        if len < 3 || (byte == b'`' && info.contains('`')) {
            return Ok(false);
        }
        self.begin(depth, None)?;
        let start = indent.position;
        let end = start + trim_blanks_end(text).len();
        let info_start =
            (end - info.trim_start_matches([' ', '\t']).trim_end().len()).max(start + len);
        self.leaf = Some(Leaf::Fence {
            start,
            end,
            byte,
            len,
            indent: indent.columns,
            opening: self.span(start, start + len),
            info: self.span(info_start, end),
            closing: None,
            lines: Vec::new(),
        });
        Ok(true)
    }

    fn start_html(
        &mut self,
        depth: &mut usize,
        cursor: &Cursor,
        text: &str,
        in_paragraph: bool,
    ) -> Result<bool, SectionEnd> {
        let Some(until) = BlockEnd::of_start(text, in_paragraph) else {
            return Ok(false);
        };
        self.begin(depth, None)?;
        self.leaf = Some(Leaf::Html {
            start: cursor.position,
            end: cursor.end,
            until,
            lines: vec![cursor.line(self.base)],
        });
        if until.ends_with(text) {
            self.close_leaf();
        }
        Ok(true)
    }

    /// Opens a block that needs a closing line. Returns the start of the line after the block.
    fn start_delimited(
        &mut self,
        depth: &mut usize,
        start: usize,
        line: &LineBounds,
    ) -> Result<Option<usize>, SectionEnd> {
        let text = self.source[start..line.end].trim_end();
        let end = start + text.len();
        let delimiter = match text {
            "$$" => Delimiter::Dollars,
            "\\[" => Delimiter::Brackets,
            _ if text.starts_with("%%") && !text[2..].contains("%%") => Delimiter::Percents,
            _ if text.len() > 4 && text.starts_with("$$") && text.ends_with("$$") => {
                self.begin(depth, None)?;
                let math = FencedText {
                    opening: self.span(start, start + 2),
                    lines: vec![Line {
                        padding: 0,
                        span: self.span(start + 2, end - 2),
                    }],
                    closing: self.span(end - 2, end),
                };
                self.push_block(start, end, BlockKind::Math(math));
                return Ok(Some(line.next));
            }
            _ => return Ok(None),
        };
        let scope = self.block_depth(*depth, None);
        let mut lines = Vec::new();
        if end > start + 2 {
            lines.push(Line {
                padding: 0,
                span: self.span(start + 2, end),
            });
        }
        let mut markers = Vec::new();
        let Some((closing, next)) =
            self.collect_until_closed(delimiter, scope, line, &mut lines, &mut markers)
        else {
            return Ok(None);
        };
        self.begin(depth, None)?;
        self.add_quote_markers(markers);
        let text = FencedText {
            opening: self.span(start, start + 2),
            lines,
            closing,
        };
        let kind = match delimiter {
            Delimiter::Percents => BlockKind::Comment(text),
            _ => BlockKind::Math(text),
        };
        self.push_block(start, self.base + closing.end(), kind);
        Ok(Some(next))
    }

    /// Collects the lines up to the one that closes `delimiter` inside the first `scope`
    /// containers. Returns the closing marker and the start of the line after it.
    fn collect_until_closed(
        &mut self,
        delimiter: Delimiter,
        scope: usize,
        opening: &LineBounds,
        lines: &mut Vec<Line>,
        markers: &mut Vec<(usize, Span)>,
    ) -> Option<(Span, usize)> {
        if scope == 1 {
            if !self.missing_closers.contains(delimiter)
                && delimiter
                    .find_closing_line(self.source, opening.next)
                    .is_none()
            {
                self.missing_closers.insert(delimiter);
            }
            if self.missing_closers.contains(delimiter) {
                self.unclosed.insert(delimiter);
                return None;
            }
        } else if self.containers[scope - 1].unclosed_until[delimiter as usize] > opening.start {
            return None;
        }
        let mut next = opening.next;
        while next < self.source.len() {
            let line = LineBounds::at(self.source, next);
            let (depth, cursor) = self.match_containers(&line, scope, markers);
            if depth < scope {
                break;
            }
            let text = cursor.text();
            if delimiter.is_closed_by(text) {
                let end = cursor.position + text.trim_end().len();
                let content = &self.source[cursor.position..end - 2];
                if !content.trim().is_empty() {
                    lines.push(Line {
                        padding: 0,
                        span: self.span(cursor.position, end - 2),
                    });
                }
                return Some((self.span(end - 2, end), line.next));
            }
            lines.push(cursor.line(self.base));
            next = line.next;
        }
        self.containers[scope - 1].unclosed_until[delimiter as usize] = next.max(opening.next);
        None
    }

    fn start_quote(
        &mut self,
        depth: &mut usize,
        cursor: &mut Cursor<'a>,
    ) -> Result<Start, SectionEnd> {
        self.begin(depth, None)?;
        let Some(marker) = self.skip_quote_marker(cursor) else {
            return Ok(Start::Nothing);
        };
        self.containers.push(Container::new(
            ContainerKind::Quote {
                markers: vec![marker],
                callout: None,
            },
            self.base + marker.start(),
            self.base + marker.end(),
        ));
        Ok(Start::Container)
    }

    fn start_footnote(
        &mut self,
        depth: &mut usize,
        cursor: &mut Cursor<'a>,
        start: usize,
        text: &str,
    ) -> Result<Start, SectionEnd> {
        if !text.starts_with("[^") {
            return Ok(Start::Nothing);
        }
        let Some(scan) = scan_label(text, 0) else {
            return Ok(Start::Nothing);
        };
        let label = &text[2..scan.inner.end];
        if label.is_empty()
            || label.contains(char::is_whitespace)
            || text.as_bytes().get(scan.end) != Some(&b':')
        {
            return Ok(Start::Nothing);
        }
        self.begin(depth, None)?;
        let end = start + scan.end + 1;
        let key = footnote_key(label);
        self.definitions.push(Definition {
            key: key.clone(),
            destination: None,
        });
        self.containers.push(Container::new(
            ContainerKind::Footnote {
                marker: self.span(start, end),
                label: self.span(start + 2, start + scan.inner.end),
                key,
            },
            start,
            end,
        ));
        cursor.skip_indent();
        cursor.skip_marker(scan.end + 1);
        cursor.skip_indent();
        Ok(Start::Container)
    }

    fn start_item(
        &mut self,
        depth: &mut usize,
        cursor: &mut Cursor<'a>,
        indent: Indent,
        line: &LineBounds,
        interrupts: bool,
    ) -> Result<Start, SectionEnd> {
        let start = indent.position;
        let text = &self.source[start..line.end];
        let Some((kind, delimiter, len)) = scan_list_marker(text) else {
            return Ok(Start::Nothing);
        };
        let is_empty = trim_blanks_end(&text[len..]).is_empty();
        // CommonMark does not let an empty item interrupt a paragraph. Here a blank after the marker
        // is enough, so that a new item looks like one before its text is typed.
        let may_interrupt =
            text.len() > len && matches!(kind, ListKind::Bullet | ListKind::Ordered { start: 1 });
        if interrupts && !may_interrupt {
            return Ok(Start::Nothing);
        }
        self.begin(depth, Some(delimiter))?;
        if !matches!(self.innermost().kind, ContainerKind::List { .. }) {
            let continuation = self.continuation.take();
            let mut list = Container::new(
                ContainerKind::List {
                    kind,
                    delimiter,
                    items: Vec::new(),
                },
                start,
                start,
            );
            list.loose = continuation.is_some_and(|previous| previous.after_blank);
            self.containers.push(list);
        }
        cursor.skip_indent();
        cursor.skip_marker(len);
        let blanks = cursor.indent().columns;
        let padding = if is_empty || blanks > CODE_INDENT {
            1
        } else {
            blanks
        };
        cursor.skip_columns(padding);
        let task = (blanks <= CODE_INDENT)
            .then(|| self.scan_task_marker(cursor))
            .flatten();
        self.containers.push(Container::new(
            ContainerKind::Item {
                marker: self.span(start, start + len),
                task,
                content_indent: indent.columns + len + padding,
            },
            start,
            task.map_or(start + len, |task| self.base + task.span.end()),
        ));
        if task.is_none() {
            return Ok(Start::Container);
        }
        cursor.skip_marker(3);
        self.leaf = Some(Leaf::Paragraph(Vec::new()));
        self.add_paragraph_line(cursor, line);
        Ok(Start::Leaf(line.next))
    }

    fn scan_task_marker(&self, cursor: &Cursor) -> Option<TaskMarker> {
        let checked = match cursor.text().as_bytes() {
            [b'[', b' ', b']', rest @ ..] if starts_blank(rest) => false,
            [b'[', b'x' | b'X', b']', rest @ ..] if starts_blank(rest) => true,
            _ => return None,
        };
        Some(TaskMarker {
            span: self.span(cursor.position, cursor.position + 3),
            checked,
        })
    }

    /// Turns the last line of the open paragraph into a table header when `text` is a delimiter
    /// row for it.
    fn start_table(&mut self, start: usize, text: &str) -> bool {
        let Some(alignments) = table::parse_delimiter_row(text) else {
            return false;
        };
        let Some(Leaf::Paragraph(lines)) = &mut self.leaf else {
            return false;
        };
        let Some(header) = lines.last().copied() else {
            return false;
        };
        let cells = table::split_row(self.source, header.start..header.end);
        if cells.cells.len() != alignments.len() {
            return false;
        }
        lines.pop();
        self.close_leaf();
        let header = cells.parse(self.source, self.base, &mut self.references);
        let end = start + trim_blanks_end(text).len();
        self.leaf = Some(Leaf::Table {
            start: self.base + header.span.start(),
            end,
            table: Box::new(Table {
                alignments,
                header,
                delimiter: self.span(start, end),
                rows: Vec::new(),
            }),
        });
        true
    }

    /// Adds text that starts no block: a paragraph line, a table row or a new paragraph.
    fn add_text(
        &mut self,
        mut depth: usize,
        cursor: Cursor,
        line: &LineBounds,
    ) -> Result<(), SectionEnd> {
        let is_matched = depth == self.containers.len();
        match &mut self.leaf {
            Some(Leaf::Paragraph(_)) => self.add_paragraph_line(&cursor, line),
            Some(Leaf::Table { end, table, .. }) if is_matched => {
                let start = cursor.indent().position;
                let row = table::split_row(self.source, start..line.end).parse(
                    self.source,
                    self.base,
                    &mut self.references,
                );
                *end = self.base + row.span.end();
                table.rows.push(row);
            }
            _ => {
                self.begin(&mut depth, None)?;
                let start = cursor.indent().position;
                self.leaf = Some(Leaf::Paragraph(Vec::new()));
                if !self.add_callout(start, line) {
                    self.add_paragraph_line(&cursor, line);
                }
            }
        }
        Ok(())
    }

    fn add_paragraph_line(&mut self, cursor: &Cursor, line: &LineBounds) {
        let start = cursor.indent().position;
        if start < line.end
            && let Some(Leaf::Paragraph(lines)) = &mut self.leaf
        {
            lines.push(Segment {
                start,
                end: line.next,
            });
        }
    }

    /// Reads `[!type]` on the first line of a quote. The rest of that line is the title.
    fn add_callout(&mut self, start: usize, line: &LineBounds) -> bool {
        let quotes = self
            .containers
            .iter()
            .filter(|container| matches!(container.kind, ContainerKind::Quote { .. }));
        if quotes.count() != 1 {
            return false;
        }
        let container = self.innermost();
        let is_first_line = container.start >= line.start && container.children.is_empty();
        if !is_first_line || !matches!(container.kind, ContainerKind::Quote { callout: None, .. }) {
            return false;
        }
        let end = start + self.source[start..line.end].trim_end().len();
        let Some(scan) = scan_callout(&self.source[start..end]) else {
            return false;
        };
        let title = self.parse_line(start + scan.len, end);
        let marker = self.span(start, start + scan.len);
        let kind = self.span(start + 2, start + 2 + scan.kind_len);
        let container = self.innermost();
        container.end = end;
        if let ContainerKind::Quote { callout, .. } = &mut container.kind {
            *callout = Some(Callout {
                marker,
                kind,
                fold: scan.fold,
                title,
            });
        }
        true
    }

    fn parse_line(&mut self, start: usize, end: usize) -> Vec<Inline> {
        if start == end {
            return Vec::new();
        }
        self.parse_lines(&[Segment { start, end }]).0
    }

    /// Parses paragraph lines and returns the end of their content.
    fn parse_lines(&mut self, lines: &[Segment]) -> (Vec<Inline>, usize) {
        let mut lines = lines.to_vec();
        let mut content_end = 0;
        if let Some(last) = lines.last_mut() {
            let text = &self.source[last.start..last.end];
            last.end = last.start + text.trim_end_matches([' ', '\t', '\r', '\n']).len();
            content_end = last.end;
        }
        let content = Content::new(self.source, self.base, &lines);
        (
            inline_parser::parse(&content, &mut self.references),
            content_end,
        )
    }

    /// Moves the link definitions at the start of the open paragraph into blocks of their own.
    fn take_definitions(&mut self) {
        let Some(Leaf::Paragraph(lines)) = &mut self.leaf else {
            return;
        };
        let starts_definition = lines
            .first()
            .is_some_and(|line| self.source.as_bytes()[line.start] == b'[');
        if !starts_definition {
            return;
        }
        let content = Content::new(self.source, self.base, lines);
        let mut consumed = 0;
        let mut blocks = Vec::new();
        while let Some(scan) = scan_definition(content.text(), consumed) {
            let key = label_key(&content.text()[scan.label.clone()]);
            let destination = unescape(&content.text()[scan.destination.clone()]);
            self.definitions.push(Definition {
                key: key.clone(),
                destination: Some(destination.into()),
            });
            blocks.push(Block {
                span: content.span(consumed..scan.content_end),
                kind: BlockKind::LinkDefinition(Box::new(LinkDefinition {
                    label: content.span(scan.label),
                    destination: content.span(scan.destination),
                    title: scan.title.map(|title| content.span(title)),
                    key,
                })),
            });
            consumed = scan.end;
        }
        let mut len = 0;
        lines.retain(|line| {
            let start = len;
            len += line.end - line.start;
            start >= consumed
        });
        for block in blocks {
            let span = block.span;
            self.push_block(self.base + span.start(), self.base + span.end(), block.kind);
        }
    }

    fn push_block(&mut self, start: usize, end: usize, kind: BlockKind) {
        let span = self.span(start, end);
        let container = self.innermost();
        container.children.push(Block { span, kind });
        container.end = container.end.max(end);
    }

    fn close_leaf(&mut self) {
        self.take_definitions();
        match self.leaf.take() {
            None => {}
            Some(Leaf::Paragraph(lines)) => {
                if let Some(first) = lines.first() {
                    let (content, end) = self.parse_lines(&lines);
                    self.push_block(first.start, end, BlockKind::Paragraph(content));
                }
            }
            Some(Leaf::Fence {
                start,
                end,
                opening,
                info,
                closing,
                lines,
                ..
            }) => {
                let fence = Some(Fence {
                    opening,
                    info,
                    closing,
                });
                self.push_block(start, end, BlockKind::Code(CodeBlock { fence, lines }));
            }
            Some(Leaf::IndentedCode { start, lines, .. }) => {
                let end = lines
                    .last()
                    .map_or(start, |line| self.base + line.span.end());
                self.push_block(
                    start,
                    end,
                    BlockKind::Code(CodeBlock { fence: None, lines }),
                );
            }
            Some(Leaf::Html {
                start, end, lines, ..
            }) => self.push_block(start, end, BlockKind::Html(lines)),
            Some(Leaf::Table { start, end, table }) => {
                self.push_block(start, end, BlockKind::Table(table));
            }
        }
    }

    /// Closes every container after the first `depth`, with the leaf inside them.
    fn close_containers(&mut self, depth: usize) {
        while self.containers.len() > depth {
            self.close_leaf();
            let Some(container) = self.containers.pop() else {
                return;
            };
            let Container {
                kind,
                start,
                end,
                children,
                loose,
                ..
            } = container;
            let kind = match kind {
                ContainerKind::Root => return,
                ContainerKind::Quote { markers, callout } => BlockKind::Quote(Quote {
                    markers,
                    callout,
                    children,
                }),
                ContainerKind::Footnote { marker, label, key } => {
                    BlockKind::FootnoteDefinition(Box::new(FootnoteDefinition {
                        marker,
                        label,
                        children,
                        key,
                    }))
                }
                ContainerKind::Conflict {
                    opening,
                    separator,
                    closing,
                } => BlockKind::Conflict(Conflict {
                    opening,
                    separator,
                    closing,
                    children,
                }),
                ContainerKind::List { kind, items, .. } => BlockKind::List(List {
                    kind,
                    tight: !loose,
                    items: Items::Here(items),
                }),
                ContainerKind::Item { marker, task, .. } => {
                    let span = self.span(start, end);
                    let list = self.innermost();
                    list.loose |= loose;
                    list.end = end;
                    if let ContainerKind::List { items, .. } = &mut list.kind {
                        items.push(ListItem {
                            span,
                            marker,
                            task,
                            children,
                        });
                    }
                    continue;
                }
            };
            self.push_block(start, end, kind);
        }
    }
}

fn skip_indent_or_blank(cursor: &mut Cursor, columns: usize, accepts_blank: bool) -> bool {
    let indent = cursor.indent();
    if indent.position == cursor.end {
        cursor.skip_columns(columns);
        return accepts_blank;
    }
    if indent.columns < columns {
        return false;
    }
    cursor.skip_columns(columns);
    true
}

fn starts_blank(rest: &[u8]) -> bool {
    matches!(rest, [] | [b' ' | b'\t', ..])
}

fn is_thematic_break(text: &str) -> bool {
    let marker = text.as_bytes()[0];
    let mut count = 0;
    for byte in text.bytes() {
        if byte == marker {
            count += 1;
        } else if !matches!(byte, b' ' | b'\t') {
            return false;
        }
    }
    count >= 3
}

/// Returns the kind, the delimiter that separates lists, and the length of a list marker.
fn scan_list_marker(text: &str) -> Option<(ListKind, u8, usize)> {
    let bytes = text.as_bytes();
    let digits = bytes
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    let delimiter = *bytes.get(digits)?;
    let kind = match (digits, delimiter) {
        (0, b'*' | b'-' | b'+') => ListKind::Bullet,
        (1..=9, b'.' | b')') => ListKind::Ordered {
            start: text[..digits].parse().ok()?,
        },
        _ => return None,
    };
    starts_blank(&bytes[digits + 1..]).then_some((kind, delimiter, digits + 1))
}

struct CalloutScan {
    kind_len: usize,
    fold: Option<Fold>,
    len: usize,
}

fn scan_callout(text: &str) -> Option<CalloutScan> {
    let body = text.strip_prefix("[!")?;
    let kind_len = body
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
        .count();
    let rest = body[kind_len..]
        .strip_prefix(']')
        .filter(|_| kind_len > 0)?;
    let fold = match rest.as_bytes().first() {
        Some(b'+') => Some(Fold::Expanded),
        Some(b'-') => Some(Fold::Collapsed),
        _ => None,
    };
    let title = rest[usize::from(fold.is_some())..].trim_start_matches([' ', '\t']);
    Some(CalloutScan {
        kind_len,
        fold,
        len: text.len() - title.len(),
    })
}
