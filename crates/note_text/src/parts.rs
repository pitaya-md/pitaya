//! The parts of a preview: what each range of a note is, and what shows in place of its syntax.

use crate::{
    callout::CalloutKind,
    code::{Code, language, language_name},
    conflict::Versions,
    highlight::{Language, language_label},
    inline::{InlineElement, InlinePart, visit_inlines},
    links::LinkTarget,
};
use markdown::{
    Alignment, Block, BlockKind, Callout, CodeBlock, ConflictSide, Document, FencedText, Fold,
    FootnoteDefinition, Heading, HeadingMarkers, Inline, List, ListItem, ListKind, Piece, Quote,
    Span, Table,
};
use note_style::{ItemMarker, Mark};
use std::ops::Range;
use theme::CalloutTypes;

/// The spaces a tab reaches to.
const TAB_STOP: usize = 4;
/// Blanks after a list marker beyond which they belong to the text.
const MAX_MARKER_GAP: usize = 4;

/// What the parts depend on besides the note.
pub struct Context<'a> {
    /// Where the callouts start that are not folded as their source says.
    pub toggled: &'a [usize],
    pub callout_types: &'a CalloutTypes,
    /// Tells which links lead to nothing.
    pub is_missing: &'a dyn Fn(&LinkTarget) -> bool,
}

pub enum Part<'a> {
    /// A look of the text, which the later marks of the same text add to. Level 0 stands for text
    /// outside of headings.
    Mark {
        range: Range<usize>,
        mark: Mark,
        heading_level: usize,
    },
    /// The room that the background of a mark takes before or after the text.
    Room {
        offset: usize,
        place: Place,
        mark: Mark,
        heading_level: usize,
    },
    CalloutTitle {
        range: Range<usize>,
        kind: &'a CalloutKind,
    },
    /// The look of the line that starts at `start`.
    Line {
        start: usize,
        look: LineLook<'a>,
    },
    Hidden {
        range: Range<usize>,
        reveal: Option<Reveal>,
    },
    /// The blanks between the marker of an item and its text.
    Indent(Range<usize>),
    /// An element in place of the source, until a selection touches `revealed_by`.
    Replaced {
        range: Range<usize>,
        element: Element<'a>,
        revealed_by: Range<usize>,
    },
    /// An element between the text.
    Inserted {
        offset: usize,
        place: Place,
        element: Element<'a>,
    },
    Table {
        range: Range<usize>,
        columns: &'a [Alignment],
    },
    /// All text between two separators of the table around it.
    Cell(Range<usize>),
    /// Lines that are left out, until a selection is all in `revealed_inside`.
    Gap {
        range: Range<usize>,
        revealed_inside: Range<usize>,
    },
    /// Where a callout starts that can be folded.
    Foldable(usize),
    Code(Code),
    Link {
        start: usize,
        target: LinkTarget,
        is_missing: bool,
    },
}

/// The side of an offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Before,
    After,
}

/// What makes hidden text show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// A selection that touches the range. Of nested ranges only the innermost counts.
    By(Range<usize>),
    /// The same, but also a selection in a range nested in this one.
    Throughout(Range<usize>),
}

pub enum LineLook<'a> {
    Heading(usize),
    Quote,
    Code {
        look: CodeLook,
        is_first: bool,
        is_last: bool,
    },
    Callout {
        kind: &'a CalloutKind,
        is_first: bool,
        is_last: bool,
    },
    Item {
        list: ListKind,
        marker: ItemMarker,
        /// The marker of the item around it.
        outer: Option<ItemMarker>,
        is_first: bool,
    },
    TableHeader,
    TableRow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeLook {
    Text,
    /// A line with nothing but a fence.
    Fence,
    Added,
    Removed,
}

pub enum Element<'a> {
    Inline {
        element: InlineElement,
        /// The length of the source before the element, when it leads somewhere.
        link: Option<usize>,
    },
    ExternalLink,
    Rule,
    Bullet,
    Checkbox {
        is_checked: bool,
    },
    CopyButton {
        language: &'a str,
    },
    CalloutIcon {
        kind: &'a CalloutKind,
        has_title: bool,
    },
    FoldButton {
        kind: &'a CalloutKind,
        is_collapsed: bool,
        /// The length of the callout before the button.
        distance: usize,
    },
    ConflictTitle {
        kind: &'a CalloutKind,
        side: ConflictSide,
    },
    ConflictButtons {
        side: ConflictSide,
        /// The length of the conflict before the buttons.
        distance: usize,
    },
}

/// Lists the parts of the pieces in `range`.
pub fn visit_parts(
    source: &str,
    document: &Document,
    range: Range<usize>,
    context: &Context,
    visit: &mut impl FnMut(Part),
) {
    if let Some(frontmatter) = document.frontmatter()
        && range.start < frontmatter.range().end
    {
        visit(Part::Mark {
            range: frontmatter.range(),
            mark: Mark::Syntax,
            heading_level: 0,
        });
        let lines = lines(source, frontmatter.range());
        for conflict in frontmatter.conflicts(source) {
            Versions::new(&conflict, |span| frontmatter.resolve(span)).visit_parts(
                &lines,
                context.callout_types,
                visit,
            );
        }
    }
    let pieces = document.pieces_in(range.clone());
    for piece in pieces.filter(|piece| range.contains(&piece.range().start)) {
        let mut visitor = Visitor {
            source,
            document,
            piece,
            context,
            lines: lines(source, piece.range()),
            heading_level: 0,
            is_done: false,
            is_in_list: false,
            outer_item: None,
            visit,
        };
        for block in piece.blocks() {
            visitor.block(block);
        }
    }
}

/// A line of the source, without its break.
pub(crate) struct Line {
    pub range: Range<usize>,
    /// Where the line goes on after the markers and the indentation of the containers around it.
    content: usize,
}

/// The lines that hold `range`, from the start of the first one.
fn lines(source: &str, range: Range<usize>) -> Vec<Line> {
    let mut start = source[..range.start]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    let mut lines = Vec::new();
    loop {
        let next = source[start..].find('\n').map(|len| start + len);
        let end = next.unwrap_or(source.len());
        let text = source[start..end].trim_end_matches('\r');
        lines.push(Line {
            range: start..start + text.len(),
            content: start,
        });
        match next {
            Some(line_break) if line_break < range.end => start = line_break + 1,
            _ => return lines,
        }
    }
}

/// The index of the line that holds `offset`.
pub(crate) fn row_at(lines: &[Line], offset: usize) -> usize {
    lines
        .partition_point(|line| line.range.start <= offset)
        .saturating_sub(1)
}

struct Visitor<'a, F> {
    source: &'a str,
    document: &'a Document,
    piece: Piece<'a>,
    context: &'a Context<'a>,
    lines: Vec<Line>,
    heading_level: usize,
    is_done: bool,
    is_in_list: bool,
    /// The first row and the marker of the innermost list item.
    outer_item: Option<(usize, ItemMarker)>,
    visit: &'a mut F,
}

impl<F: FnMut(Part)> Visitor<'_, F> {
    fn resolve(&self, span: Span) -> Range<usize> {
        self.piece.resolve(span)
    }

    /// The indices of the lines that `range` touches.
    fn rows(&self, range: &Range<usize>) -> Range<usize> {
        let first = self.row(range.start);
        first..self.row(range.end.max(range.start)) + 1
    }

    fn row(&self, offset: usize) -> usize {
        row_at(&self.lines, offset)
    }

    fn line(&mut self, row: usize, look: LineLook) {
        let start = self.lines[row].range.start;
        (self.visit)(Part::Line { start, look });
    }

    fn mark(&mut self, range: Range<usize>, mark: Mark) {
        if range.is_empty() {
            return;
        }
        (self.visit)(Part::Mark {
            range: range.clone(),
            mark,
            heading_level: self.heading_level,
        });
        if self.is_done && mark != Mark::Done {
            (self.visit)(Part::Mark {
                range,
                mark: Mark::Done,
                heading_level: 0,
            });
        }
    }

    /// Marks a text and gives its background the room that it takes beside the text.
    fn boxed(&mut self, range: Range<usize>, mark: Mark) {
        self.mark(range.clone(), mark);
        if !range.is_empty() {
            for (offset, place) in [(range.start, Place::Before), (range.end, Place::After)] {
                (self.visit)(Part::Room {
                    offset,
                    place,
                    mark,
                    heading_level: self.heading_level,
                });
            }
        }
    }

    fn link(&mut self, range: Range<usize>, target: LinkTarget) {
        let is_missing = (self.context.is_missing)(&target);
        if is_missing {
            self.mark(range.clone(), Mark::MissingLink);
        }
        (self.visit)(Part::Link {
            start: range.start,
            target,
            is_missing,
        });
    }

    fn hide(&mut self, range: Range<usize>) {
        (self.visit)(Part::Hidden {
            range,
            reveal: None,
        });
    }

    fn hide_until(&mut self, range: Range<usize>, scope: Range<usize>) {
        (self.visit)(Part::Hidden {
            range,
            reveal: Some(Reveal::By(scope)),
        });
    }

    fn replace(&mut self, range: Range<usize>, element: Element, revealed_by: Range<usize>) {
        (self.visit)(Part::Replaced {
            range,
            element,
            revealed_by,
        });
    }

    fn insert(&mut self, offset: usize, place: Place, element: Element) {
        (self.visit)(Part::Inserted {
            offset,
            place,
            element,
        });
    }

    /// Hides syntax unless a selection touches `scope`.
    fn syntax(&mut self, range: Range<usize>, scope: &Range<usize>) {
        if !range.is_empty() {
            self.mark(range.clone(), Mark::Syntax);
            self.hide_until(range, scope.clone());
        }
    }

    fn block(&mut self, block: &Block) {
        let range = self.resolve(block.span);
        match &block.kind {
            BlockKind::Paragraph(content) => {
                self.outdent(&range);
                self.inlines(content);
            }
            BlockKind::Heading(heading) => self.heading(heading, &range),
            BlockKind::ThematicBreak => {
                self.outdent(&range);
                self.mark(range.clone(), Mark::Syntax);
                self.replace(range.clone(), Element::Rule, range);
            }
            BlockKind::Code(code) => self.code(code, &range),
            BlockKind::Math(math) => self.math(math, &range),
            BlockKind::Comment(_) => {
                self.outdent(&range);
                self.mark(range, Mark::Comment);
            }
            BlockKind::Html(_) | BlockKind::LinkDefinition(_) => {
                self.outdent(&range);
                self.mark(range, Mark::Syntax);
            }
            BlockKind::Quote(quote) => match &quote.callout {
                Some(callout) => self.callout(quote, callout, &range),
                None => self.quote(quote),
            },
            BlockKind::List(list) => {
                for item in self.piece.items(list) {
                    self.item(list, item);
                }
            }
            BlockKind::Table(table) => {
                self.outdent(&range);
                self.table(table, &range);
            }
            BlockKind::FootnoteDefinition(definition) => self.footnote(definition, &range),
            BlockKind::Conflict(conflict) => {
                let versions = Versions::new(conflict, |span| self.resolve(span));
                versions.visit_parts(&self.lines, self.context.callout_types, self.visit);
                self.blocks(&conflict.children);
            }
        }
    }

    fn blocks(&mut self, blocks: &[Block]) {
        for block in blocks {
            self.block(block);
        }
    }

    fn inlines(&mut self, inlines: &[Inline]) {
        visit_inlines(
            self.source,
            self.document,
            self.piece,
            inlines,
            &mut |part| match part {
                InlinePart::Mark(range, mark) => self.boxed(range, mark),
                InlinePart::ExternalLink(end) => {
                    self.insert(end, Place::After, Element::ExternalLink);
                }
                InlinePart::Link(range, target) => self.link(range, target),
                InlinePart::Syntax { range, scope } => self.hide_until(range, scope),
                InlinePart::Element {
                    range,
                    element,
                    is_link,
                } => {
                    let link = is_link.then_some(range.len());
                    self.hide_until(range.clone(), range.clone());
                    let element = Element::Inline { element, link };
                    self.insert(range.end, Place::After, element);
                }
            },
        );
    }

    /// The last cell of a row that no pipe closes reaches to the end of the line, and a row with too
    /// few cells gets a place for the next one there.
    fn table(&mut self, table: &Table, range: &Range<usize>) {
        let first = self.row(range.start);
        let line = self.lines[first].range.start;
        let is_beside_marker = self.outer_item.is_some_and(|(row, _)| row == first);
        let start = if is_beside_marker { range.start } else { line };
        (self.visit)(Part::Table {
            range: start..range.end,
            columns: &table.alignments,
        });

        let delimiter = self.resolve(table.delimiter);
        let delimiter = self.lines[self.row(delimiter.start)].range.clone();
        self.mark(delimiter.clone(), Mark::Syntax);
        let header_end = self.lines[self.row(self.resolve(table.header.span).end)]
            .range
            .end;
        (self.visit)(Part::Gap {
            range: header_end..delimiter.end,
            revealed_inside: delimiter,
        });

        for (index, row) in std::iter::once(&table.header)
            .chain(&table.rows)
            .enumerate()
        {
            let line = self.row(self.resolve(row.span).start);
            let look = match index {
                0 => LineLook::TableHeader,
                _ => LineLook::TableRow,
            };
            self.line(line, look);
            let line_end = self.lines[line].range.end;
            let mut open_from = self.resolve(row.span).end;
            for (index, cell) in row.cells.iter().enumerate() {
                let mut range = self.resolve(cell.span);
                if index + 1 == row.cells.len() && range.end == open_from {
                    range.end = line_end;
                    open_from = line_end + 1;
                }
                (self.visit)(Part::Cell(range.clone()));
                self.escaped_pipes(&range);
                self.inlines(&cell.content);
            }
            if row.cells.len() < table.alignments.len() && open_from <= line_end {
                (self.visit)(Part::Cell(open_from..line_end));
            }
        }
    }

    /// Hides the backslashes that keep the pipes of a cell from ending it.
    fn escaped_pipes(&mut self, cell: &Range<usize>) {
        let pipes = self.source[cell.clone()].match_indices("\\|");
        for (index, _) in pipes {
            let start = cell.start + index;
            self.hide(start..start + 1);
        }
    }

    /// Hides the blanks before each line of a block in a list, which show nesting only in the
    /// source.
    fn outdent(&mut self, range: &Range<usize>) {
        if !self.is_in_list {
            return;
        }
        for row in self.rows(range) {
            self.consume(row, usize::MAX);
        }
    }

    /// Hides the blanks where a line goes on, up to a column, and moves past them.
    fn consume(&mut self, row: usize, column: usize) {
        let line = &self.lines[row];
        let start = line.content;
        let mut at = column_of(self.source, line.range.start, start);
        let mut end = start;
        for character in self.source[start..line.range.end].chars() {
            let next = match character {
                ' ' => at + 1,
                '\t' => at + TAB_STOP - at % TAB_STOP,
                _ => break,
            };
            if at >= column {
                break;
            }
            at = next;
            end += character.len_utf8();
        }
        if start < end {
            self.lines[row].content = end;
            self.hide(start..end);
        }
    }

    fn heading(&mut self, heading: &Heading, range: &Range<usize>) {
        self.outdent(range);
        self.heading_level = usize::from(heading.level);
        for row in self.rows(range) {
            self.line(row, LineLook::Heading(self.heading_level));
        }
        // The range of a heading leaves out the blanks around it, and a caret can be in them.
        let rows = self.rows(range);
        let lines = self.lines[rows.start].range.start..self.lines[rows.end - 1].range.end;
        match heading.markers {
            HeadingMarkers::Atx { opening, closing } => {
                self.heading_syntax(self.resolve(opening), &lines);
                if let Some(closing) = closing {
                    self.heading_syntax(self.resolve(closing), &lines);
                }
            }
            HeadingMarkers::Setext { underline } => {
                let underline = self.resolve(underline);
                let row = self.row(underline.start);
                let text_end = self.lines[row.saturating_sub(1)].range.end;
                self.heading_syntax(text_end..underline.end, &lines);
            }
        }
        self.inlines(&heading.content);
        self.heading_level = 0;
    }

    /// Hides syntax unless a selection touches the lines of its heading.
    fn heading_syntax(&mut self, range: Range<usize>, lines: &Range<usize>) {
        if !range.is_empty() {
            self.mark(range.clone(), Mark::Syntax);
            (self.visit)(Part::Hidden {
                range,
                reveal: Some(Reveal::Throughout(lines.clone())),
            });
        }
    }

    /// A row that holds nothing but a fence is space enough between the text and the edge.
    fn code_lines(
        &mut self,
        rows: Range<usize>,
        opens_blank: bool,
        closes_blank: bool,
        is_comparison: bool,
    ) {
        for row in rows.clone() {
            let (is_first, is_last) = (row == rows.start, row + 1 == rows.end);
            let start = self.lines[row].content;
            let look = match self.source.as_bytes().get(start) {
                _ if is_first && opens_blank || is_last && closes_blank => CodeLook::Fence,
                Some(b'+') if is_comparison => CodeLook::Added,
                Some(b'-') if is_comparison => CodeLook::Removed,
                _ => CodeLook::Text,
            };
            self.line(
                row,
                LineLook::Code {
                    look,
                    is_first,
                    is_last,
                },
            );
        }
    }

    fn code(&mut self, code: &CodeBlock, range: &Range<usize>) {
        let is_closed = code.fence.is_some_and(|fence| fence.closing.is_some());
        let is_comparison = code.fence.as_ref().is_some_and(|fence| {
            let language = language(&self.source[self.resolve(fence.info)]);
            language.is_some_and(Language::is_comparison)
        });
        let rows = self.rows(range);
        self.code_lines(rows, code.fence.is_some(), is_closed, is_comparison);
        for line in &code.lines {
            let start = self.resolve(line.span).start;
            let row = self.row(start);
            let content = self.lines[row].content;
            if content < start {
                self.hide(content..start);
            }
        }
        if let Some(fence) = &code.fence {
            let info = &self.source[self.resolve(fence.info)];
            if let Some(language) = language(info) {
                let lines = code.lines.iter();
                let lines = lines.map(|line| self.resolve(line.span)).collect();
                (self.visit)(Part::Code(Code {
                    start: range.start,
                    language,
                    lines,
                }));
            }
            let language = language_label(language_name(info));
            let button = Element::CopyButton { language };
            self.insert(range.start, Place::Before, button);
            self.consume(self.row(range.start), usize::MAX);
            self.syntax(self.resolve(fence.opening), range);
            let info = self.resolve(fence.info);
            self.mark(info.clone(), Mark::CodeLanguage);
            if !info.is_empty() {
                self.hide_until(info, range.clone());
            }
            if let Some(closing) = fence.closing {
                let closing = self.resolve(closing);
                self.consume(self.row(closing.start), usize::MAX);
                self.syntax(closing, range);
            }
        }
    }

    fn math(&mut self, math: &FencedText, range: &Range<usize>) {
        self.code_lines(self.rows(range), true, true, false);
        self.outdent(range);
        self.syntax(self.resolve(math.opening), range);
        self.syntax(self.resolve(math.closing), range);
    }

    /// Hides the markers of a quote, each until a selection touches its line.
    fn quote_markers(&mut self, quote: &Quote) {
        for marker in &quote.markers {
            let marker = self.resolve(*marker);
            let row = self.row(marker.start);
            let line = &mut self.lines[row];
            line.content = marker.end;
            let scope = marker.start..line.range.end;
            self.syntax(marker, &scope);
        }
    }

    fn quote(&mut self, quote: &Quote) {
        for marker in &quote.markers {
            let row = self.row(self.resolve(*marker).start);
            self.line(row, LineLook::Quote);
        }
        self.quote_markers(quote);
        self.blocks(&quote.children);
    }

    fn callout(&mut self, quote: &Quote, callout: &Callout, range: &Range<usize>) {
        let kind = CalloutKind::new(
            &self.source[self.resolve(callout.kind)],
            self.context.callout_types,
        );
        let marker = self.resolve(callout.marker);
        let title = self.lines[self.row(marker.start)].range.clone();
        let line_marker = quote.markers.first().copied().unwrap_or(callout.marker);
        let scope = self.resolve(line_marker).start..title.end;
        let is_collapsed = callout.fold.is_some_and(|fold| {
            (self.visit)(Part::Foldable(marker.start));
            (fold == Fold::Collapsed) != self.context.toggled.contains(&marker.start)
        });
        let body = title.end..range.end;
        let is_collapsed = is_collapsed && !body.is_empty();

        let rows = self.rows(range);
        for row in rows.clone() {
            let is_first = row == rows.start;
            let is_last = row + 1 == rows.end || is_first && is_collapsed;
            self.line(
                row,
                LineLook::Callout {
                    kind: &kind,
                    is_first,
                    is_last,
                },
            );
        }
        self.quote_markers(quote);

        (self.visit)(Part::CalloutTitle {
            range: marker.start..title.end,
            kind: &kind,
        });
        self.mark(marker.clone(), Mark::Syntax);
        let icon = Element::CalloutIcon {
            kind: &kind,
            has_title: !self.source[marker.end..title.end].trim().is_empty(),
        };
        self.replace(marker.clone(), icon, scope);
        self.inlines(&callout.title);
        if callout.fold.is_some() {
            let button = Element::FoldButton {
                kind: &kind,
                is_collapsed,
                distance: title.end - marker.start,
            };
            self.insert(title.end, Place::After, button);
        }
        if is_collapsed {
            let first = self.lines[self.row(body.start) + 1].range.start;
            self.hide_until(body.clone(), first..body.end);
        }
        self.blocks(&quote.children);
    }

    fn item(&mut self, list: &List, item: &ListItem) {
        let range = self.resolve(item.span);
        let marker = self.resolve(item.marker);
        let rows = self.rows(&range);
        let look = match list.kind {
            _ if item.task.is_some() => ItemMarker::Checkbox,
            ListKind::Bullet => ItemMarker::Bullet,
            ListKind::Ordered { .. } => ItemMarker::Number {
                digits: marker.len().saturating_sub(1),
            },
        };
        let outer = self.outer_item.map(|(_, marker)| marker);
        for row in rows.clone() {
            self.line(
                row,
                LineLook::Item {
                    list: list.kind,
                    marker: look,
                    outer,
                    is_first: row == rows.start,
                },
            );
        }

        self.consume(rows.start, usize::MAX);
        let line = self.lines[rows.start].range.clone();
        let content = marker.end + blanks(&self.source[marker.end..line.end]);
        self.lines[rows.start].content = content;
        let gap = column_of(self.source, line.start, content)
            - column_of(self.source, line.start, marker.end);
        let indentation = if content == line.end || gap > MAX_MARKER_GAP {
            column_of(self.source, line.start, marker.end) + 1
        } else {
            column_of(self.source, line.start, content)
        };
        for row in rows.start + 1..rows.end {
            self.consume(row, indentation);
        }

        let is_in_list = std::mem::replace(&mut self.is_in_list, true);
        let was_done = self.is_done;
        let outer_item = self.outer_item.replace((rows.start, look));
        match item.task {
            Some(task) => {
                let checkbox = self.resolve(task.span);
                let scope = marker.start..checkbox.end;
                self.is_done = false;
                self.syntax(marker.start..checkbox.start, &scope);
                self.mark(checkbox.clone(), Mark::Syntax);
                let element = Element::Checkbox {
                    is_checked: task.checked,
                };
                self.replace(checkbox.clone(), element, scope);
                let text = checkbox.end + blanks(&self.source[checkbox.end..line.end]);
                self.indent(checkbox.end..text);
                self.lines[rows.start].content = text;
                self.is_done = task.checked;
            }
            None => {
                self.is_done = false;
                match list.kind {
                    ListKind::Bullet => {
                        self.mark(marker.clone(), Mark::Syntax);
                        self.replace(marker.clone(), Element::Bullet, marker.clone());
                    }
                    ListKind::Ordered { .. } => self.mark(marker.clone(), Mark::ListNumber),
                }
                self.indent(marker.end..content);
            }
        }
        for child in &item.children {
            if self.is_done && !matches!(child.kind, BlockKind::List(_)) {
                self.mark(self.resolve(child.span), Mark::Done);
            }
            self.block(child);
        }
        self.is_done = was_done;
        self.outer_item = outer_item;
        self.is_in_list = is_in_list;
    }

    fn indent(&mut self, gap: Range<usize>) {
        if !gap.is_empty() {
            (self.visit)(Part::Indent(gap));
        }
    }

    fn footnote(&mut self, definition: &FootnoteDefinition, range: &Range<usize>) {
        let is_in_list = std::mem::replace(&mut self.is_in_list, true);
        self.outdent(range);
        self.is_in_list = is_in_list;
        let marker = self.resolve(definition.marker);
        self.mark(marker.clone(), Mark::FootnoteLabel);
        let text = &self.source[marker.clone()];
        if let Some(label) = text.strip_prefix("[^").and_then(|text| text.find(']')) {
            let label = marker.start + 2..marker.start + 2 + label;
            let scope = marker.start..self.lines[self.row(marker.start)].range.end;
            self.syntax(marker.start..label.start, &scope);
            self.syntax(label.end..marker.end, &scope);
        }
        self.blocks(&definition.children);
    }
}

fn blanks(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t']).len()
}

fn column_of(source: &str, line: usize, offset: usize) -> usize {
    source[line..offset]
        .chars()
        .fold(0, |column, character| match character {
            '\t' => column + TAB_STOP - column % TAB_STOP,
            _ => column + 1,
        })
}
