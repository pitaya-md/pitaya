use std::{collections::HashMap, mem, num::NonZeroU16, ops::Range, rc::Rc};

use css::Color;
use krilla::tagging::{ListNumbering, TableHeaderScope, Tag, TagKind};
use markdown::Alignment as CellAlignment;
use mermaid::Canceller;
use parley::Alignment;

use super::{
    look::{BODY_HEIGHT, BODY_WIDTH, HEADING_LINE_HEIGHT, LINE_HEIGHT, PIXEL, TEXT_SIZE},
    pagination,
    text::{Anchor, Base, Draft, Goto, Setter, Text},
};
use crate::{
    diagram::instead,
    page::{Block, Callout, Heading, Inline, List, Page, Table, plain_text},
};

const NORMAL: f32 = 400.;
const SEMIBOLD: f32 = 600.;
const CODE_SCALE: f32 = 0.88;
/// Under a paragraph, a list and the like, for the size of the text.
const BLOCK_SPACE: f32 = 0.9;
const BOX_PADDING: (f32, f32) = (16. * PIXEL, 12. * PIXEL);
const BOX_RADIUS: f32 = 8. * PIXEL;
const CELL_PADDING: (f32, f32) = (10. * PIXEL, 6. * PIXEL);
const LIST_INDENT: f32 = 1.6;
const QUOTE_BAR: f32 = 3. * PIXEL;
/// Keeps a cell from breaking when its column is just as wide as its text.
const ROUNDING: f32 = 0.1;
/// Halves the page width until the rest is far less than a point.
const LEVEL_STEPS: usize = 20;
/// A row that is taller breaks between its lines.
const TALLEST_ROW: f32 = BODY_HEIGHT / 2.;

/// A page as a column of any height.
pub(crate) struct Flow {
    pub pieces: Vec<Piece>,
    pub grounds: Vec<Ground>,
    pub tables: Vec<pagination::Table>,
    pub outline: Vec<Entry>,
    pub nodes: Nodes,
    pub links: Vec<Goto>,
}

/// A part of the column that is on one page.
#[derive(Default)]
pub(crate) struct Piece {
    /// Between this and what is above, but not at the top of a page.
    pub space: f32,
    pub height: f32,
    pub stays_with_next: bool,
    pub content: Vec<Content>,
    pub anchors: Vec<Anchor>,
    /// Where a marker of a list goes.
    pub baseline: Option<f32>,
}

pub(crate) enum Content {
    Line(Line),
    Check {
        left: f32,
        baseline: f32,
        size: f32,
        is_done: bool,
        node: NodeId,
    },
    Rule {
        left: f32,
        width: f32,
        color: Color,
    },
    /// The frame of the cells in a row.
    Cells {
        edges: Rc<[f32]>,
        ground: Option<Color>,
        has_top: bool,
        has_bottom: bool,
    },
}

/// One line of a text.
#[derive(Clone)]
pub(crate) struct Line {
    pub text: Rc<Text>,
    pub index: usize,
    pub left: f32,
    /// From the top of the piece.
    pub top: f32,
    pub node: NodeId,
}

/// Something behind the pieces, on every page that has one of them.
pub(crate) struct Ground {
    pub pieces: Range<usize>,
    pub left: f32,
    pub width: f32,
    pub color: Color,
    pub radius: f32,
}

/// A heading in the outline of the file.
pub(crate) struct Entry {
    pub level: u8,
    pub title: String,
    pub piece: usize,
}

/// What the parts of the page mean, for programs that read it aloud.
pub(crate) struct Nodes(pub Vec<Node>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct NodeId(pub usize);

pub(crate) struct Node {
    pub tag: Option<TagKind>,
    pub children: Vec<Child>,
}

pub(crate) enum Child {
    Node(NodeId),
    Content(krilla::tagging::Identifier),
}

impl Default for Nodes {
    fn default() -> Self {
        Self(vec![Node {
            tag: None,
            children: Vec::new(),
        }])
    }
}

impl Nodes {
    pub const ROOT: NodeId = NodeId(0);

    pub fn add(&mut self, tag: impl Into<TagKind>, parent: NodeId) -> NodeId {
        let id = NodeId(self.0.len());
        self.0.push(Node {
            tag: Some(tag.into()),
            children: Vec::new(),
        });
        self.0[parent.0].children.push(Child::Node(id));
        id
    }
}

/// Where a block goes, and how its text looks.
#[derive(Clone, Copy)]
struct Place {
    left: f32,
    width: f32,
    size: f32,
    color: Color,
    /// How many lists are around it.
    depth: usize,
    node: NodeId,
}

impl Place {
    fn inset(self, left: f32, right: f32) -> Self {
        Self {
            left: self.left + left,
            width: (self.width - left - right).max(1.),
            ..self
        }
    }

    fn base(&self) -> Base {
        Base {
            size: self.size,
            weight: NORMAL,
            color: self.color,
            line_height: LINE_HEIGHT,
            is_code: false,
            alignment: Alignment::Start,
        }
    }

    fn space(&self) -> f32 {
        BLOCK_SPACE * self.size
    }
}

enum Marker {
    Text {
        text: Rc<Text>,
        right: f32,
        node: NodeId,
    },
    Check {
        left: f32,
        size: f32,
        is_done: bool,
        node: NodeId,
    },
}

struct Builder {
    setter: Setter,
    flow: Flow,
    /// The space that the last block asks for under it.
    space: f32,
    /// Markers of items that have no line yet.
    markers: Vec<Marker>,
    anchors: Vec<Anchor>,
}

impl Flow {
    pub fn of(page: &Page, canceller: &Canceller) -> Self {
        let mut builder = Builder {
            setter: Setter::new(canceller),
            flow: Self {
                pieces: Vec::new(),
                grounds: Vec::new(),
                tables: Vec::new(),
                outline: Vec::new(),
                nodes: Nodes::default(),
                links: Vec::new(),
            },
            space: 0.,
            markers: Vec::new(),
            anchors: Vec::new(),
        };
        let place = Place {
            left: 0.,
            width: BODY_WIDTH,
            size: TEXT_SIZE,
            color: builder.setter.look.theme.tokens.semantic.text.primary,
            depth: 0,
            node: Nodes::ROOT,
        };
        let starts_with_title =
            matches!(page.blocks.first(), Some(Block::Heading(heading)) if heading.level == 1);
        if !starts_with_title {
            builder.heading(1, &[Inline::Text(page.title.clone())], place);
        }
        builder.blocks(&page.blocks, place);
        builder.footnotes(&page.footnotes, place);
        builder.flow.links = mem::take(&mut builder.setter.links);
        builder.flow
    }

    /// The first piece with each anchor.
    pub fn anchors(&self) -> HashMap<&Anchor, usize> {
        let mut anchors = HashMap::new();
        for (index, piece) in self.pieces.iter().enumerate() {
            for anchor in &piece.anchors {
                anchors.entry(anchor).or_insert(index);
            }
        }
        anchors
    }
}

impl Builder {
    fn push(&mut self, mut piece: Piece) {
        piece.space = piece.space.max(mem::take(&mut self.space));
        piece.anchors.append(&mut self.anchors);
        if let Some(baseline) = piece.baseline {
            for marker in self.markers.drain(..) {
                piece.content.push(match marker {
                    Marker::Check {
                        left,
                        size,
                        is_done,
                        node,
                    } => Content::Check {
                        left,
                        baseline,
                        size,
                        is_done,
                        node,
                    },
                    Marker::Text { text, right, node } => {
                        let own = text.layout.first_baseline().unwrap_or_default();
                        Content::Line(Line {
                            left: right - text.layout.width(),
                            top: baseline - own,
                            text,
                            index: 0,
                            node,
                        })
                    }
                });
            }
        }
        self.flow.pieces.push(piece);
    }

    /// Blank room that stays with what it is the edge of.
    fn padding(&mut self, height: f32, stays_with_next: bool) {
        self.push(Piece {
            height,
            stays_with_next,
            ..Piece::default()
        });
    }

    /// One piece for each line. The first two and the last two stay together.
    fn lines(&mut self, text: Text, place: Place, space: f32, stays_with_next: bool) {
        let text = Rc::new(text);
        let count = text.layout.len();
        for (index, line) in text.layout.lines().enumerate() {
            let metrics = line.metrics();
            let range = line.text_range();
            let anchors = text
                .anchors
                .iter()
                .filter(|(place, _)| range.contains(place));
            self.push(Piece {
                space: if index == 0 { space } else { 0. },
                height: metrics.block_max_coord - metrics.block_min_coord,
                stays_with_next: match index + 1 == count {
                    true => stays_with_next,
                    false => index == 0 || index + 2 == count,
                },
                baseline: Some(metrics.baseline - metrics.block_min_coord),
                anchors: anchors.map(|(_, anchor)| anchor.clone()).collect(),
                content: vec![Content::Line(Line {
                    text: text.clone(),
                    index,
                    left: place.left,
                    top: 0.,
                    node: place.node,
                })],
            });
        }
    }

    fn ground(&mut self, start: usize, left: f32, width: f32, color: Color, radius: f32) {
        self.flow.grounds.push(Ground {
            pieces: start..self.flow.pieces.len(),
            left,
            width,
            color,
            radius,
        });
    }

    fn blocks(&mut self, blocks: &[Block], place: Place) {
        for block in blocks {
            if self.setter.is_cancelled() {
                return;
            }
            self.block(block, place);
        }
    }

    fn block(&mut self, block: &Block, place: Place) {
        match block {
            Block::Paragraph(content) => self.paragraph(content, None, place, place.space()),
            Block::Heading(heading) => {
                let Heading { level, id, content } = heading;
                self.anchors.push(Anchor::Heading(id.clone()));
                self.heading(*level, content, place);
            }
            Block::Rule => {
                let color = self.setter.look.theme.tokens.semantic.border.default;
                self.rule(1.8 * place.size, place, color, false);
                self.space = 1.8 * place.size;
            }
            Block::Code(code) => self.code(code, place),
            Block::Math(source) => {
                let base = Base {
                    alignment: Alignment::Center,
                    ..place.base()
                };
                let source_base = Base {
                    is_code: true,
                    size: CODE_SCALE * place.size,
                    ..base
                };
                let draft = self.setter.formula(source, base);
                let draft = draft.unwrap_or_else(|| Draft::verbatim(source, source_base));
                self.figure(&draft, place);
            }
            Block::Diagram(diagram) => {
                let draft = self.setter.diagram(diagram, place.base());
                match draft {
                    Some(draft) => self.figure(&draft, place),
                    None => self.block(&instead(diagram), place),
                }
            }
            Block::Quote(children) => {
                let start = self.flow.pieces.len();
                let semantic = &self.setter.look.theme.tokens.semantic;
                let (bar, color) = (semantic.border.strong, semantic.text.secondary);
                let node = self.flow.nodes.add(Tag::BlockQuote, place.node);
                let inner = place.inset(QUOTE_BAR + place.size, 0.);
                self.blocks(
                    children,
                    Place {
                        color,
                        node,
                        ..inner
                    },
                );
                self.ground(start, place.left, QUOTE_BAR, bar, 0.);
                self.space = place.space();
            }
            Block::Callout(callout) => self.callout(callout, place),
            Block::List(list) => {
                self.list(list, place);
                self.space = place.space();
            }
            Block::Table(table) => self.table(table, place),
        }
    }

    fn figure(&mut self, draft: &Draft, place: Place) {
        let node = self.flow.nodes.add(Tag::P, place.node);
        let text = self.setter.set(draft, place.width);
        self.lines(text, Place { node, ..place }, 0., false);
        self.space = place.space();
    }

    /// `back` leads from a footnote to where the text refers to it.
    fn paragraph(&mut self, content: &[Inline], back: Option<usize>, place: Place, space: f32) {
        let mut draft = self.setter.draft(content, place.base());
        if let Some(index) = back {
            let goto = Goto::Anchor(Anchor::Reference(index));
            self.setter.write_link(" ↩", goto, &mut draft);
        }
        if draft.is_empty() {
            return;
        }
        let node = self.flow.nodes.add(Tag::P, place.node);
        let text = self.setter.set(&draft, place.width);
        self.lines(text, Place { node, ..place }, 0., false);
        self.space = space;
    }

    fn heading(&mut self, level: u8, content: &[Inline], place: Place) {
        let tokens = &self.setter.look.theme.tokens.heading;
        let scale = match level {
            1 => 1.75,
            2 => 1.45,
            3 => 1.2,
            _ => 1.,
        };
        let base = Base {
            size: scale * place.size,
            weight: tokens.font_weight.value(),
            color: tokens.h1_color,
            line_height: HEADING_LINE_HEIGHT,
            ..place.base()
        };
        let draft = self.setter.draft(content, base);
        if draft.is_empty() {
            return;
        }
        let title = plain_text(content);
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        let rank = NonZeroU16::new(level.into()).unwrap_or(NonZeroU16::MIN);
        let tag = Tag::Hn(rank, Some(title.clone()));
        let node = self.flow.nodes.add(tag, place.node);
        if !title.is_empty() {
            self.flow.outline.push(Entry {
                level,
                title,
                piece: self.flow.pieces.len(),
            });
        }
        let text = self.setter.set(&draft, place.width);
        let start = self.flow.pieces.len();
        self.lines(text, Place { node, ..place }, 1.4 * base.size, true);
        for piece in &mut self.flow.pieces[start..] {
            piece.stays_with_next = true;
        }
        self.space = 0.5 * base.size;
    }

    fn rule(&mut self, space: f32, place: Place, color: Color, stays_with_next: bool) {
        self.push(Piece {
            space,
            height: PIXEL,
            stays_with_next,
            content: vec![Content::Rule {
                left: place.left,
                width: place.width,
                color,
            }],
            ..Piece::default()
        });
    }

    fn code(&mut self, code: &str, place: Place) {
        let ground = self.setter.look.theme.tokens.semantic.bg.code;
        let base = Base {
            is_code: true,
            size: CODE_SCALE * place.size,
            ..place.base()
        };
        let node = self.flow.nodes.add(Tag::Code, place.node);
        let inner = place.inset(BOX_PADDING.0, BOX_PADDING.0);
        let code = code.strip_suffix('\n').unwrap_or(code);
        let text = self.setter.set(&Draft::verbatim(code, base), inner.width);
        let start = self.flow.pieces.len();
        self.padding(BOX_PADDING.1, true);
        self.lines(text, Place { node, ..inner }, 0., true);
        self.padding(BOX_PADDING.1, false);
        self.ground(start, place.left, place.width, ground, BOX_RADIUS);
        self.space = place.space();
    }

    fn callout(&mut self, callout: &Callout, place: Place) {
        let (color, ground) = self.setter.look.callout(callout);
        let node = self.flow.nodes.add(Tag::Div, place.node);
        let inner = Place {
            node,
            ..place.inset(BOX_PADDING.0, BOX_PADDING.0)
        };
        let start = self.flow.pieces.len();
        self.padding(BOX_PADDING.1, true);
        let base = Base {
            weight: SEMIBOLD,
            color,
            ..place.base()
        };
        let title = self.setter.draft(&callout.title, base);
        if !title.is_empty() {
            let node = self.flow.nodes.add(Tag::P, node);
            let text = self.setter.set(&title, inner.width);
            self.lines(text, Place { node, ..inner }, 0., true);
            self.space = 0.4 * place.size;
        }
        self.blocks(&callout.children, inner);
        self.space = 0.;
        self.padding(BOX_PADDING.1, false);
        self.keep_together(start);
        // It comes before what is in it, so that it is drawn under that.
        let order = self
            .flow
            .grounds
            .partition_point(|ground| ground.pieces.start < start);
        self.ground(start, place.left, place.width, ground, BOX_RADIUS);
        self.flow.grounds[order..].rotate_right(1);
        self.space = place.space();
    }

    fn keep_together(&mut self, start: usize) {
        let pieces = &mut self.flow.pieces[start..];
        let height: f32 = pieces.iter().map(|piece| piece.space + piece.height).sum();
        if height <= BODY_HEIGHT
            && let [others @ .., _] = pieces
        {
            for piece in others {
                piece.stays_with_next = true;
            }
        }
    }

    fn list(&mut self, list: &List, place: Place) {
        let numbering = match (list.start, place.depth) {
            (Some(_), _) => ListNumbering::Decimal,
            (None, 0) => ListNumbering::Disc,
            (None, 1) => ListNumbering::Circle,
            (None, _) => ListNumbering::Square,
        };
        let node = self.flow.nodes.add(Tag::L(numbering), place.node);
        let indent = LIST_INDENT * place.size;
        for (index, item) in list.items.iter().enumerate() {
            let node = self.flow.nodes.add(Tag::LI, node);
            let label = self.flow.nodes.add(Tag::Lbl, node);
            let marker = match (item.is_done, list.start) {
                (Some(is_done), _) => Marker::Check {
                    left: place.left + 0.2 * place.size,
                    size: 0.8 * place.size,
                    is_done,
                    node: label,
                },
                (None, start) => {
                    let words = match (start, place.depth) {
                        (Some(start), _) => format!("{}.", u64::from(start) + index as u64),
                        (None, 0) => "•".to_owned(),
                        (None, 1) => "◦".to_owned(),
                        (None, _) => "▪".to_owned(),
                    };
                    let draft = Draft::verbatim(&words, place.base());
                    Marker::Text {
                        text: Rc::new(self.setter.set(&draft, f32::MAX)),
                        right: place.left + indent - 0.4 * place.size,
                        node: label,
                    }
                }
            };
            self.markers.push(marker);
            let body = Place {
                depth: place.depth + 1,
                node: self.flow.nodes.add(Tag::LBody, node),
                ..place.inset(indent, 0.)
            };
            self.item(&item.children, list.is_tight, None, body);
        }
    }

    fn item(&mut self, children: &[Block], is_tight: bool, back: Option<usize>, place: Place) {
        let last = children.len().saturating_sub(1);
        for (index, child) in children.iter().enumerate() {
            match child {
                Block::Paragraph(content) => {
                    let space = match (is_tight, index == last) {
                        (true, _) => 0.,
                        (false, true) => 0.3 * place.size,
                        (false, false) => place.space(),
                    };
                    let back = back.filter(|_| index == last);
                    self.paragraph(content, back, place, space);
                }
                Block::List(list) => {
                    self.list(list, place);
                    self.space = 0.;
                }
                child => self.block(child, place),
            }
        }
        if back.is_some() && !matches!(children.last(), Some(Block::Paragraph(_))) {
            self.paragraph(&[], back, place, 0.);
        }
        if !self.markers.is_empty() {
            let text = self
                .setter
                .set(&Draft::verbatim(" ", place.base()), place.width);
            self.lines(text, place, 0., false);
        }
    }

    fn footnotes(&mut self, footnotes: &[Vec<Block>], place: Place) {
        if footnotes.is_empty() {
            return;
        }
        let place = Place {
            size: CODE_SCALE * place.size,
            ..place
        };
        let color = self.setter.look.theme.tokens.semantic.border.default;
        self.rule(2.5 * place.size, place, color, true);
        self.space = place.size;
        let list = self
            .flow
            .nodes
            .add(Tag::L(ListNumbering::Decimal), place.node);
        for (index, children) in footnotes.iter().enumerate() {
            let node = self.flow.nodes.add(Tag::LI, list);
            let label = self.flow.nodes.add(Tag::Lbl, node);
            let draft = Draft::verbatim(&format!("{}.", index + 1), place.base());
            let indent = LIST_INDENT * place.size;
            self.markers.push(Marker::Text {
                text: Rc::new(self.setter.set(&draft, f32::MAX)),
                right: place.left + indent - 0.4 * place.size,
                node: label,
            });
            self.anchors.push(Anchor::Note(index));
            let body = Place {
                depth: 1,
                node: self.flow.nodes.add(Tag::LBody, node),
                ..place.inset(indent, 0.)
            };
            self.item(children, false, Some(index), body);
        }
    }

    fn table(&mut self, table: &Table, place: Place) {
        let columns = table.header.len();
        if columns == 0 {
            return;
        }
        let draft = |setter: &mut Setter, cells: &[Vec<Inline>], weight: f32| -> Vec<Draft> {
            let cells = cells.iter().zip(&table.alignments);
            let drafts = cells.map(|(cell, alignment)| {
                let base = Base {
                    weight,
                    alignment: match alignment {
                        CellAlignment::None => Alignment::Start,
                        CellAlignment::Left => Alignment::Left,
                        CellAlignment::Center => Alignment::Center,
                        CellAlignment::Right => Alignment::Right,
                    },
                    ..place.base()
                };
                setter.draft(cell, base)
            });
            drafts.collect()
        };
        let header = draft(&mut self.setter, &table.header, SEMIBOLD);
        let rows = table.rows.iter();
        let rows: Vec<_> = rows
            .map(|row| draft(&mut self.setter, row, NORMAL))
            .collect();
        let widths =
            self.column_widths(columns, std::iter::once(&header).chain(&rows), place.width);
        let mut edges = vec![place.left];
        for width in widths {
            edges.push(edges[edges.len() - 1] + width);
        }
        let edges: Rc<[f32]> = edges.into();

        let node = self.flow.nodes.add(Tag::Table, place.node);
        let ground = self.setter.look.theme.tokens.semantic.bg.secondary;
        let start = self.flow.pieces.len();
        self.row(&header, &edges, Some(ground), Place { node, ..place });
        let end = self.flow.pieces.len();
        for piece in &mut self.flow.pieces[start..] {
            piece.stays_with_next = true;
        }
        for row in &rows {
            self.row(row, &edges, None, Place { node, ..place });
        }
        self.flow.tables.push(pagination::Table {
            header: start..end,
            rows: end..self.flow.pieces.len(),
        });
        self.space = place.space();
    }

    /// Every column gets what its longest word needs. Then they grow to the same width, except for
    /// those that need less.
    fn column_widths<'a>(
        &mut self,
        columns: usize,
        rows: impl Iterator<Item = &'a Vec<Draft>>,
        width: f32,
    ) -> Vec<f32> {
        let padding = 2. * CELL_PADDING.0 + ROUNDING;
        let widest = (width / columns as f32 - padding).max(1.);
        let mut needs = vec![(padding, padding); columns];
        for row in rows {
            for (need, draft) in needs.iter_mut().zip(row) {
                let widths = self
                    .setter
                    .set(draft, widest)
                    .layout
                    .calculate_content_widths();
                need.0 = need.0.max(widths.min + padding);
                need.1 = need.1.max(widths.max + padding);
            }
        }
        let sum = |level: f32| {
            needs
                .iter()
                .map(|need| level.clamp(need.0, need.1))
                .sum::<f32>()
        };
        let (least, most) = (sum(0.), sum(f32::MAX));
        if most <= width || least >= width {
            let share = |need: &(f32, f32)| match most <= width {
                true => need.1 * width / most,
                false => need.0 * width / least,
            };
            return needs.iter().map(share).collect();
        }
        let (mut low, mut high) = (0., width);
        for _ in 0..LEVEL_STEPS {
            let middle = (low + high) / 2.;
            match sum(middle) <= width {
                true => low = middle,
                false => high = middle,
            }
        }
        needs.iter().map(|need| low.clamp(need.0, need.1)).collect()
    }

    fn row(&mut self, cells: &[Draft], edges: &Rc<[f32]>, ground: Option<Color>, place: Place) {
        let node = self.flow.nodes.add(Tag::TR, place.node);
        let mut lines = Vec::new();
        let mut tallest = 0_f32;
        for (index, draft) in cells.iter().enumerate() {
            let node = match ground {
                Some(_) => self.flow.nodes.add(Tag::TH(TableHeaderScope::Column), node),
                None => self.flow.nodes.add(Tag::TD, node),
            };
            let width = edges[index + 1] - edges[index] - 2. * CELL_PADDING.0;
            let text = Rc::new(self.setter.set(draft, width.max(1.)));
            for anchor in &text.anchors {
                self.anchors.push(anchor.1.clone());
            }
            tallest = tallest.max(text.layout.height());
            let left = edges[index] + CELL_PADDING.0;
            let mut waiting: Vec<_> = (0..text.layout.len())
                .map(|index| Line {
                    text: text.clone(),
                    index,
                    left,
                    top: 0.,
                    node,
                })
                .collect();
            waiting.reverse();
            lines.push(waiting);
        }
        let is_split = tallest > TALLEST_ROW;
        let mut is_first = true;
        loop {
            let above = if is_first { CELL_PADDING.1 } else { 0. };
            let (mut content, mut height, mut baseline) = (Vec::new(), 0_f32, None);
            for waiting in &mut lines {
                let mut bottom = 0.;
                while let Some(line) = waiting.last() {
                    let Some(own) = line.text.layout.get(line.index) else {
                        break;
                    };
                    let metrics = own.metrics();
                    let own_height = metrics.block_max_coord - metrics.block_min_coord;
                    if is_split && bottom > 0. {
                        break;
                    }
                    let top = above + bottom;
                    baseline.get_or_insert(top + metrics.baseline - metrics.block_min_coord);
                    content.push(Content::Line(Line {
                        top,
                        ..line.clone()
                    }));
                    bottom += own_height;
                    waiting.pop();
                }
                height = height.max(bottom);
            }
            let is_last = lines.iter().all(Vec::is_empty);
            let frame = Content::Cells {
                edges: edges.clone(),
                ground,
                has_top: is_first,
                has_bottom: is_last,
            };
            content.insert(0, frame);
            let below = if is_last { CELL_PADDING.1 } else { 0. };
            self.push(Piece {
                height: above + height + below,
                stays_with_next: is_first && !is_last,
                content,
                baseline,
                ..Piece::default()
            });
            if is_last {
                return;
            }
            is_first = false;
        }
    }
}
