use crate::{Conflict, Inline, Marker, Span};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub span: Span,
    pub kind: BlockKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BlockKind {
    Paragraph(Vec<Inline>),
    Heading(Heading),
    ThematicBreak,
    Code(CodeBlock),
    Html(Vec<Line>),
    /// `$$` or `\[` on lines of their own.
    Math(FencedText),
    /// A `%%` comment that covers whole lines.
    Comment(FencedText),
    Quote(Quote),
    List(List),
    Table(Box<Table>),
    LinkDefinition(Box<LinkDefinition>),
    FootnoteDefinition(Box<FootnoteDefinition>),
    Conflict(Conflict),
}

/// One line of verbatim content, without the markers and indentation of its containers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// Columns left over from a tab that a container consumed only in part.
    pub padding: u8,
    /// The text, without its line ending.
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub markers: HeadingMarkers,
    pub content: Vec<Inline>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadingMarkers {
    /// `## ` and the optional ` ##`, with the blanks that separate them from the content.
    Atx {
        opening: Span,
        closing: Option<Span>,
    },
    Setext {
        underline: Span,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeBlock {
    /// Absent for an indented code block.
    pub fence: Option<Fence>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fence {
    pub opening: Span,
    /// The text after the opening fence. Its first word is the language.
    pub info: Span,
    pub closing: Option<Span>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FencedText {
    pub opening: Span,
    pub lines: Vec<Line>,
    pub closing: Span,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quote {
    /// One `> ` per line that has one.
    pub markers: Vec<Span>,
    /// A quote inside another quote never has one.
    pub callout: Option<Callout>,
    pub children: Vec<Block>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callout {
    /// `[!type]` with its fold sign and the blanks before the title.
    pub marker: Span,
    pub kind: Span,
    pub fold: Option<Fold>,
    pub title: Vec<Inline>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Expanded,
    Collapsed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct List {
    pub kind: ListKind,
    /// A tight list has no blank lines between its blocks.
    pub tight: bool,
    pub(crate) items: Items,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Items {
    Here(Vec<ListItem>),
    /// Every item is in a piece of its own and has the coordinates of that piece.
    InPieces,
}

impl List {
    /// The items that have the coordinates of the list.
    pub(crate) fn own_items(&self) -> &[ListItem] {
        match &self.items {
            Items::Here(items) => items,
            Items::InPieces => &[],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Ordered { start: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListItem {
    pub span: Span,
    /// `-` or `1.`, without the blanks after it.
    pub marker: Span,
    pub task: Option<TaskMarker>,
    pub children: Vec<Block>,
}

/// `[ ]` or `[x]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskMarker {
    pub span: Span,
    pub checked: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub alignments: Vec<Alignment>,
    pub header: TableRow,
    pub delimiter: Span,
    pub rows: Vec<TableRow>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
    None,
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableRow {
    pub span: Span,
    pub pipes: Vec<Span>,
    /// The cells that the source has, which can be fewer or more than the columns.
    pub cells: Vec<TableCell>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TableCell {
    /// Everything between the pipes, blanks included.
    pub span: Span,
    pub content: Vec<Inline>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkDefinition {
    pub label: Span,
    pub destination: Span,
    pub title: Option<Span>,
    pub(crate) key: Box<str>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FootnoteDefinition {
    /// `[^label]:`.
    pub marker: Span,
    pub label: Span,
    pub children: Vec<Block>,
    pub(crate) key: Box<str>,
}

impl Block {
    /// The blocks of both versions of a conflict, or else the block itself.
    pub fn parts(&self) -> &[Block] {
        match &self.kind {
            BlockKind::Conflict(conflict) => &conflict.children,
            _ => std::slice::from_ref(self),
        }
    }

    /// The children that have the coordinates of the block.
    pub(crate) fn own_children(&self) -> impl Iterator<Item = &Block> {
        let (blocks, items): (&[Block], &[ListItem]) = match &self.kind {
            BlockKind::Quote(quote) => (&quote.children, &[]),
            BlockKind::FootnoteDefinition(definition) => (&definition.children, &[]),
            BlockKind::Conflict(conflict) => (&conflict.children, &[]),
            BlockKind::List(list) => (&[], list.own_items()),
            _ => (&[], &[]),
        };
        blocks
            .iter()
            .chain(items.iter().flat_map(|item| &item.children))
    }

    pub(crate) fn as_list(&self) -> Option<&List> {
        match &self.kind {
            BlockKind::List(list) => Some(list),
            _ => None,
        }
    }

    /// The inline content that belongs to this block and not to a child block.
    pub fn inlines(&self) -> impl Iterator<Item = &Inline> {
        let (inlines, table): (&[Inline], Option<&Table>) = match &self.kind {
            BlockKind::Paragraph(content) => (content, None),
            BlockKind::Heading(heading) => (&heading.content, None),
            BlockKind::Quote(quote) => (
                quote.callout.as_ref().map_or(&[], |callout| &callout.title),
                None,
            ),
            BlockKind::Table(table) => (&[], Some(table)),
            _ => (&[], None),
        };
        let cells = table
            .into_iter()
            .flat_map(|table| std::iter::once(&table.header).chain(&table.rows))
            .flat_map(|row| &row.cells)
            .flat_map(|cell| &cell.content);
        inlines.iter().chain(cells)
    }

    /// Visits the markers of this block and its inline content, without its items and children.
    pub(crate) fn visit_markers(&self, visit: &mut impl FnMut(Marker)) {
        self.visit_own_markers(visit);
        for inline in self.inlines() {
            inline.visit_markers(visit);
        }
    }

    fn visit_own_markers(&self, visit: &mut impl FnMut(Marker)) {
        let mut mark = |owner: Span, span: Span| visit(Marker { owner, span });
        match &self.kind {
            BlockKind::Heading(heading) => match heading.markers {
                HeadingMarkers::Atx { opening, closing } => {
                    mark(self.span, opening);
                    if let Some(closing) = closing {
                        mark(self.span, closing);
                    }
                }
                HeadingMarkers::Setext { underline } => mark(self.span, underline),
            },
            BlockKind::ThematicBreak => mark(self.span, self.span),
            BlockKind::Code(code) => {
                if let Some(fence) = &code.fence {
                    mark(self.span, fence.opening.cover(fence.info));
                    if let Some(closing) = fence.closing {
                        mark(self.span, closing);
                    }
                }
            }
            BlockKind::Math(text) | BlockKind::Comment(text) => {
                mark(self.span, text.opening);
                mark(self.span, text.closing);
            }
            BlockKind::Quote(quote) => {
                for marker in &quote.markers {
                    mark(self.span, *marker);
                }
                if let Some(callout) = &quote.callout {
                    mark(self.span, callout.marker);
                }
            }
            BlockKind::Table(table) => {
                mark(self.span, table.delimiter);
                for row in std::iter::once(&table.header).chain(&table.rows) {
                    for pipe in &row.pipes {
                        mark(row.span, *pipe);
                    }
                }
            }
            BlockKind::FootnoteDefinition(definition) => mark(self.span, definition.marker),
            BlockKind::Conflict(conflict) => {
                let lines = [conflict.opening, conflict.closing];
                for line in lines.into_iter().chain(conflict.separator) {
                    mark(line, line);
                }
            }
            BlockKind::Paragraph(_)
            | BlockKind::Html(_)
            | BlockKind::List(_)
            | BlockKind::LinkDefinition(_) => {}
        }
    }
}
