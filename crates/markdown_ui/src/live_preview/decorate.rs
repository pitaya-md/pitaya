use super::{
    code::{Code, language, language_name},
    conflict::Versions,
    widgets::{PreviewContext, WidgetKeys, Widgets},
};
use crate::{
    callout::CalloutKind,
    highlight::{Language, language_label},
    inline::{InlinePart, visit_inlines},
    open_link::LinkTarget,
    style::{ItemMarker, Mark, MarkdownStyle},
};
use editor::{Decoration, LineStyle, TableStyle};
use gpui::{Pixels, TextAlign};
use markdown::{
    Alignment, Block, BlockKind, Callout, CodeBlock, Document, FencedText, Fold,
    FootnoteDefinition, Heading, HeadingMarkers, Inline, List, ListItem, ListKind, Piece, Quote,
    Span, Table,
};
use std::{ops::Range, sync::Arc};

/// The spaces a tab reaches to.
const TAB_STOP: usize = 4;
/// Blanks after a list marker beyond which they belong to the text.
const MAX_MARKER_GAP: usize = 4;

pub(super) struct Decorated {
    pub decorations: Vec<Decoration>,
    /// Where the callouts start that can be folded.
    pub folds: Vec<usize>,
    pub code: Vec<Code>,
    pub links: Vec<DecoratedLink>,
}

pub(super) struct DecoratedLink {
    pub start: usize,
    pub target: LinkTarget,
    pub is_missing: bool,
}

impl DecoratedLink {
    pub fn is_other_in(&self, context: &PreviewContext) -> bool {
        self.is_missing != context.is_missing(&self.target)
    }
}

/// Decorates the pieces in `range`.
pub(super) fn decorate(
    source: &str,
    document: &Document,
    range: Range<usize>,
    toggled: &[usize],
    context: &PreviewContext,
    keys: &mut WidgetKeys,
) -> Decorated {
    let mut decorated = Decorated {
        decorations: Vec::new(),
        folds: Vec::new(),
        code: Vec::new(),
        links: Vec::new(),
    };
    if let Some(frontmatter) = document.frontmatter()
        && range.start < frontmatter.range().end
    {
        let syntax = context.style.mark(Mark::Syntax, 0).clone();
        decorated
            .decorations
            .push(Decoration::mark(frontmatter.range(), syntax));
        let lines = lines(source, frontmatter.range());
        for conflict in frontmatter.conflicts(source) {
            Versions::new(&conflict, |span| frontmatter.resolve(span)).decorate(
                &lines,
                &context.style,
                &mut Widgets { context, keys },
                &mut decorated.decorations,
            );
        }
    }
    let pieces = document.pieces_in(range.clone());
    for piece in pieces.filter(|piece| range.contains(&piece.range().start)) {
        let mut decorator = Decorator {
            source,
            document,
            piece,
            style: &context.style,
            lines: lines(source, piece.range()),
            toggled,
            widgets: Widgets { context, keys },
            heading_level: 0,
            is_done: false,
            is_in_list: false,
            outer_item: None,
            decorated: &mut decorated,
        };
        for block in piece.blocks() {
            decorator.block(block);
        }
    }
    decorated
}

/// A line of the source, without its break.
pub(super) struct Line {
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
pub(super) fn row_at(lines: &[Line], offset: usize) -> usize {
    lines
        .partition_point(|line| line.range.start <= offset)
        .saturating_sub(1)
}

struct Decorator<'a> {
    source: &'a str,
    document: &'a Document,
    piece: Piece<'a>,
    style: &'a Arc<MarkdownStyle>,
    lines: Vec<Line>,
    toggled: &'a [usize],
    widgets: Widgets<'a>,
    heading_level: usize,
    is_done: bool,
    is_in_list: bool,
    /// The first row and the marker of the innermost list item.
    outer_item: Option<(usize, ItemMarker)>,
    decorated: &'a mut Decorated,
}

impl Decorator<'_> {
    fn resolve(&self, span: Span) -> Range<usize> {
        self.piece.resolve(span)
    }

    fn push(&mut self, decoration: Decoration) {
        self.decorated.decorations.push(decoration);
    }

    /// The indices of the lines that `range` touches.
    fn rows(&self, range: &Range<usize>) -> Range<usize> {
        let first = self.row(range.start);
        first..self.row(range.end.max(range.start)) + 1
    }

    fn row(&self, offset: usize) -> usize {
        row_at(&self.lines, offset)
    }

    fn line_style(&mut self, row: usize, style: &Arc<LineStyle>) {
        self.push(Decoration::line(self.lines[row].range.start, style.clone()));
    }

    fn mark(&mut self, range: Range<usize>, mark: Mark) {
        if range.is_empty() {
            return;
        }
        let style = self.style.mark(mark, self.heading_level).clone();
        self.push(Decoration::mark(range.clone(), style));
        if self.is_done && mark != Mark::Done {
            let done = self.style.mark(Mark::Done, 0).clone();
            self.push(Decoration::mark(range, done));
        }
    }

    /// Marks a text and gives its background the room that it takes beside the text.
    fn boxed(&mut self, range: Range<usize>, mark: Mark) {
        let outset = self.style.mark(mark, self.heading_level).outset;
        self.mark(range.clone(), mark);
        if outset > Pixels::ZERO && !range.is_empty() {
            for (offset, side) in [(range.start, -1), (range.end, 1)] {
                let space = self.widgets.space(outset);
                self.push(Decoration::inline(offset, side, space));
            }
        }
    }

    fn link(&mut self, range: Range<usize>, target: LinkTarget) {
        let is_missing = self.widgets.context.is_missing(&target);
        if is_missing {
            self.mark(range.clone(), Mark::MissingLink);
        }
        self.decorated.links.push(DecoratedLink {
            start: range.start,
            target,
            is_missing,
        });
    }

    /// Hides syntax unless a selection touches `scope`.
    fn syntax(&mut self, range: Range<usize>, scope: &Range<usize>) {
        if !range.is_empty() {
            self.mark(range.clone(), Mark::Syntax);
            self.push(Decoration::hide(range).revealed_by(scope.clone()));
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
                let rule = self.widgets.rule();
                self.push(Decoration::replace(range.clone(), rule).revealed_by(range));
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
                self.versions(&versions);
                self.blocks(&conflict.children);
            }
        }
    }

    fn versions(&mut self, versions: &Versions) {
        let decorations = &mut self.decorated.decorations;
        versions.decorate(&self.lines, self.style, &mut self.widgets, decorations);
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
                    let icon = self.widgets.external_link();
                    self.push(Decoration::inline(end, 1, icon));
                }
                InlinePart::Link(range, target) => self.link(range, target),
                InlinePart::Syntax { range, scope } => {
                    self.push(Decoration::hide(range).revealed_by(scope));
                }
                InlinePart::Element {
                    range,
                    element,
                    is_link,
                } => {
                    let element = self
                        .widgets
                        .element(element, is_link.then_some(range.len()));
                    self.push(Decoration::hide(range.clone()).revealed_by(range.clone()));
                    self.push(Decoration::inline(range.end, 1, element));
                }
            },
        );
    }

    /// The last cell of a row that no pipe closes reaches to the end of the line, and a row with too
    /// few cells gets a place for the next one there.
    fn table(&mut self, table: &Table, range: &Range<usize>) {
        let style = self.style.clone();
        let first = self.row(range.start);
        let line = self.lines[first].range.start;
        let is_beside_marker = self.outer_item.is_some_and(|(row, _)| row == first);
        let start = if is_beside_marker { range.start } else { line };
        let alignments = table.alignments.iter();
        let columns = alignments.map(|alignment| match alignment {
            Alignment::None | Alignment::Left => TextAlign::Left,
            Alignment::Center => TextAlign::Center,
            Alignment::Right => TextAlign::Right,
        });
        let look = TableStyle {
            columns: columns.collect(),
            ..style.table.look.clone()
        };
        self.push(Decoration::table(start..range.end, look));

        let delimiter = self.resolve(table.delimiter);
        let delimiter = self.lines[self.row(delimiter.start)].range.clone();
        self.mark(delimiter.clone(), Mark::Syntax);
        let header_end = self.lines[self.row(self.resolve(table.header.span).end)]
            .range
            .end;
        self.push(Decoration::gap(header_end..delimiter.end).revealed_inside(delimiter));

        let rows = std::iter::once((&table.header, &style.table.header));
        let rows = rows.chain(table.rows.iter().map(|row| (row, &style.table.cell)));
        for (row, text) in rows {
            let line = self.row(self.resolve(row.span).start);
            self.line_style(line, text);
            let line_end = self.lines[line].range.end;
            let mut open_from = self.resolve(row.span).end;
            for (index, cell) in row.cells.iter().enumerate() {
                let mut range = self.resolve(cell.span);
                if index + 1 == row.cells.len() && range.end == open_from {
                    range.end = line_end;
                    open_from = line_end + 1;
                }
                self.push(Decoration::cell(range.clone()));
                self.escaped_pipes(&range);
                self.inlines(&cell.content);
            }
            if row.cells.len() < table.alignments.len() && open_from <= line_end {
                self.push(Decoration::cell(open_from..line_end));
            }
        }
    }

    /// Hides the backslashes that keep the pipes of a cell from ending it.
    fn escaped_pipes(&mut self, cell: &Range<usize>) {
        let pipes = self.source[cell.clone()].match_indices("\\|");
        for (index, _) in pipes {
            let start = cell.start + index;
            self.push(Decoration::hide(start..start + 1));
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
            self.push(Decoration::hide(start..end));
        }
    }

    fn heading(&mut self, heading: &Heading, range: &Range<usize>) {
        self.outdent(range);
        self.heading_level = usize::from(heading.level);
        let style = self.style.heading(self.heading_level).clone();
        for row in self.rows(range) {
            self.line_style(row, &style);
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
            self.push(Decoration::hide(range).revealed_throughout(lines.clone()));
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
        let style = self.style.clone();
        for row in rows.clone() {
            let (is_first, is_last) = (row == rows.start, row + 1 == rows.end);
            let start = self.lines[row].content;
            let lines = match self.source.as_bytes().get(start) {
                _ if is_first && opens_blank || is_last && closes_blank => &style.fenced_code,
                Some(b'+') if is_comparison => &style.added_code,
                Some(b'-') if is_comparison => &style.removed_code,
                _ => &style.code,
            };
            self.line_style(row, lines.line(is_first, is_last));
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
                self.push(Decoration::hide(content..start));
            }
        }
        if let Some(fence) = &code.fence {
            let info = &self.source[self.resolve(fence.info)];
            if let Some(language) = language(info) {
                self.decorated.code.push(Code {
                    start: range.start,
                    language,
                    lines: code
                        .lines
                        .iter()
                        .map(|line| self.resolve(line.span))
                        .collect(),
                });
            }
            let label = language_label(language_name(info)).to_owned();
            let button = self.widgets.copy_button(label.into());
            self.push(Decoration::inline(range.start, -1, button));
            self.consume(self.row(range.start), usize::MAX);
            self.syntax(self.resolve(fence.opening), range);
            let info = self.resolve(fence.info);
            self.mark(info.clone(), Mark::CodeLanguage);
            if !info.is_empty() {
                self.push(Decoration::hide(info).revealed_by(range.clone()));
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
        let style = self.style.quote.clone();
        for marker in &quote.markers {
            let row = self.row(self.resolve(*marker).start);
            self.line_style(row, &style);
        }
        self.quote_markers(quote);
        self.blocks(&quote.children);
    }

    fn callout(&mut self, quote: &Quote, callout: &Callout, range: &Range<usize>) {
        let kind = CalloutKind::new(
            &self.source[self.resolve(callout.kind)],
            self.style.callout_types(),
        );
        let marker = self.resolve(callout.marker);
        let title = self.lines[self.row(marker.start)].range.clone();
        let line_marker = quote.markers.first().copied().unwrap_or(callout.marker);
        let scope = self.resolve(line_marker).start..title.end;
        let is_collapsed = callout.fold.is_some_and(|fold| {
            self.decorated.folds.push(marker.start);
            (fold == Fold::Collapsed) != self.toggled.contains(&marker.start)
        });
        let body = title.end..range.end;
        let is_collapsed = is_collapsed && !body.is_empty();

        let style = self.style.callout(&kind).clone();
        let rows = self.rows(range);
        for row in rows.clone() {
            let is_first = row == rows.start;
            let is_last = row + 1 == rows.end || is_first && is_collapsed;
            self.line_style(row, style.lines.line(is_first, is_last));
        }
        self.quote_markers(quote);

        self.push(Decoration::mark(marker.start..title.end, style.title));
        self.mark(marker.clone(), Mark::Syntax);
        let icon = self
            .widgets
            .callout_icon(&kind, !self.source[marker.end..title.end].trim().is_empty());
        self.push(Decoration::replace(marker.clone(), icon).revealed_by(scope));
        self.inlines(&callout.title);
        if callout.fold.is_some() {
            let distance = title.end - marker.start;
            let button = self.widgets.fold_button(&kind, is_collapsed, distance);
            self.push(Decoration::inline(title.end, 1, button));
        }
        if is_collapsed {
            let first = self.lines[self.row(body.start) + 1].range.start;
            self.push(Decoration::hide(body.clone()).revealed_by(first..body.end));
        }
        self.blocks(&quote.children);
    }

    fn item(&mut self, list: &List, item: &ListItem) {
        let range = self.resolve(item.span);
        let marker = self.resolve(item.marker);
        let rows = self.rows(&range);
        let style = self.style.clone();
        let look = match list.kind {
            _ if item.task.is_some() => ItemMarker::Checkbox,
            ListKind::Bullet => ItemMarker::Bullet,
            ListKind::Ordered { .. } => ItemMarker::Number {
                digits: marker.len().saturating_sub(1),
            },
        };
        let style = style.item(list.kind, look, self.outer_item.map(|(_, marker)| marker));
        self.line_style(rows.start, &style.first);
        for row in rows.start + 1..rows.end {
            self.line_style(row, &style.rest);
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
                let widget = self.widgets.checkbox(task.checked);
                self.push(Decoration::replace(checkbox.clone(), widget).revealed_by(scope));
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
                        let bullet = self.widgets.bullet();
                        self.push(
                            Decoration::replace(marker.clone(), bullet).revealed_by(marker.clone()),
                        );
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
            self.push(Decoration::indent(gap));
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
