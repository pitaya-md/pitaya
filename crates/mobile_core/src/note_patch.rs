use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    iter,
    ops::Range,
    sync::Arc,
};

use formula::Display;
use markdown::Document;
use note_text::{
    Context, Element, Part, Reveal,
    code::{Code, Colored, Uncolored},
    visit_parts,
};
use plugin_looks::{Classes, Run};
use text::Snapshot;

use crate::{
    CellAlignment, NoteCell, NoteTable, NoteTableRow,
    drawn_sources::{DrawnContent, DrawnSource, drawn_sources},
    note_embed::FormulaKey,
    note_folds::Folds,
    note_look::{LineButton, LineKey, LineLayer, NoteLook, TextKey, TextLayer},
};

/// How a part of a note looks. It always has whole lines. Offsets and lengths are in UTF-16 units,
/// as both systems count them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotePatch {
    pub start: u32,
    pub length: u32,
    /// They follow each other from `start`, without gaps.
    pub spans: Vec<NoteSpan>,
    /// Lines that are not here have the line style 0.
    pub lines: Vec<NoteLines>,
}

/// A stretch of the source with one look.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Record)]
pub struct NoteSpan {
    pub length: u32,
    /// For [`NoteLook::text_styles`].
    pub style: u32,
    pub content: SpanContent,
}

/// What shows where a stretch of the source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum SpanContent {
    Text,
    /// Syntax that takes no room, because the cursor is not in what it belongs to.
    Hidden,
    /// Takes the room from the first indent of its line to the other one.
    Bullet,
    /// Takes the same room as a bullet.
    Checkbox {
        is_checked: bool,
    },
    /// Drawn across the line.
    Rule,
    /// The icon of a callout, and its name when it has no title.
    CalloutTitle {
        /// For [`NoteLook::callout_titles`].
        number: u32,
    },
    /// A text of a plugin.
    Added {
        /// For [`NoteLook::added_texts`].
        number: u32,
    },
    /// A picture, a formula, a table, or a card with the name of an embedded note.
    Embed {
        /// For [`NoteLook::embeds`].
        number: u32,
    },
}

/// Whole lines that follow each other and have one look.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteLines {
    pub start: u32,
    pub length: u32,
    /// For [`NoteLook::line_styles`].
    pub style: u32,
}

/// How much code gets its colors with each letter. In longer code they follow when the person pauses.
const MOST_CODE_AT_ONCE: usize = 4_000;
/// Both systems lay out all cells of a table at once. A larger one shows its source.
const MOST_CELLS: usize = 500;

/// A part of a note with all that decides how it looks.
pub(crate) struct Painted {
    pub range: Range<usize>,
    parts: Parts,
}

/// The edits between two looks at a note, as one.
#[derive(Clone, Debug, Default)]
pub(crate) struct Moved {
    pub replaced: Range<usize>,
    pub inserted: Range<usize>,
}

impl Moved {
    fn offset(&self, offset: usize) -> usize {
        if offset <= self.replaced.start {
            offset
        } else if offset >= self.replaced.end {
            offset - self.replaced.end + self.inserted.end
        } else {
            self.inserted.start
        }
    }

    pub fn range(&self, range: &Range<usize>) -> Range<usize> {
        self.offset(range.start)..self.offset(range.end)
    }
}

/// The ranges that only one of two lists has with the same look, between what both have at their
/// ends.
fn differing<'a, T: PartialEq>(
    after: impl DoubleEndedIterator<Item = (Range<usize>, T)> + Clone + 'a,
    before: impl DoubleEndedIterator<Item = (Range<usize>, T)> + Clone + 'a,
) -> Option<Range<usize>> {
    let (mut after, mut before) = (after.peekable(), before.peekable());
    while let (Some(one), Some(other)) = (after.peek(), before.peek())
        && one == other
    {
        after.next();
        before.next();
    }
    let (mut after, mut before) = (after.rev().peekable(), before.rev().peekable());
    while let (Some(one), Some(other)) = (after.peek(), before.peek())
        && one == other
    {
        after.next();
        before.next();
    }
    after.chain(before).map(|(range, _)| range).reduce(union)
}

pub(crate) fn union(one: Range<usize>, other: Range<usize>) -> Range<usize> {
    one.start.min(other.start)..one.end.max(other.end)
}

pub(crate) struct Painter<'a> {
    pub source: &'a str,
    pub text: Snapshot,
    pub document: &'a Document,
    pub look: &'a NoteLook,
    /// Where the callouts start that are not folded as their source says.
    pub toggled: &'a [usize],
    pub folds: &'a Folds,
    /// What plugins show, in order.
    pub added: &'a [(Range<usize>, Added)],
    /// Where the cursor or the selection is. Syntax shows only there.
    pub cursor: Option<Range<usize>>,
    /// A match of a search, which shows the source of what is drawn there.
    pub found: Option<&'a Range<usize>>,
}

/// Something in place of a part of the source.
struct Cover {
    range: Range<usize>,
    /// The number of [`SpanContent::Added`] is from [`NoteLook::added_number`] until the text around it
    /// is known.
    content: SpanContent,
    reveal: Option<Reveal>,
}

/// What a plugin does with a part of the source.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Added {
    Class(Classes),
    Text(Arc<[Run]>),
}

/// What shows in place of a source.
struct Drawn {
    range: Range<usize>,
    content: SpanContent,
    /// The lines of a block lose the look that its source has.
    is_block: bool,
}

struct Table {
    range: Range<usize>,
    columns: Vec<CellAlignment>,
    /// Each with the index of its first mark. Those of a cell follow each other.
    cells: Vec<(Range<usize>, usize)>,
}

#[derive(Default)]
struct Parts {
    marks: Vec<(Range<usize>, TextLayer)>,
    lines: BTreeMap<usize, Vec<LineLayer>>,
    covers: Vec<Cover>,
    code: Vec<Code>,
    /// Where the element that stands for the marker of an item ends, and what reveals it.
    marker: Option<(usize, Range<usize>)>,
    /// The name of the language of each block that has a button to copy it, by its first line.
    languages: BTreeMap<usize, Box<str>>,
    /// Lines that are left out, until a selection is all in the second range.
    gaps: Vec<(Range<usize>, Range<usize>)>,
    tables: Vec<Table>,
    /// The classes of plugins, which are also the last marks.
    added: Vec<(Range<usize>, TextLayer)>,
    /// Where the callouts start that can be folded.
    foldable: Vec<usize>,
    /// The first line of each fold.
    folded: BTreeSet<usize>,
    /// Whether the last callout has a title.
    has_title: bool,
}

/// What a tap does before it can move the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    /// The marker of the task, and whether it is done.
    Checkbox(Range<usize>, bool),
    /// Where the callout starts.
    Fold(usize),
}

impl Parts {
    fn add(&mut self, part: Part, look: &NoteLook) {
        match part {
            Part::Mark {
                range,
                mark,
                heading_level,
            } => self.marks.push((
                range,
                TextLayer::Mark {
                    mark,
                    heading_level,
                },
            )),
            Part::CalloutTitle { range, kind } => {
                let title = TextLayer::CalloutTitle(look.callout(kind));
                self.marks.push((range, title));
            }
            Part::Line { start, look: line } => {
                let layers = self.lines.entry(start).or_default();
                layers.push(look.line_layer(&line));
            }
            Part::Hidden { range, reveal } => self.covers.push(Cover {
                range,
                content: SpanContent::Hidden,
                reveal,
            }),
            Part::Indent(range) => {
                if let Some((end, scope)) = self.marker.take()
                    && end == range.start
                {
                    self.covers.push(Cover {
                        range,
                        content: SpanContent::Hidden,
                        reveal: Some(Reveal::By(scope)),
                    });
                }
            }
            Part::Replaced {
                range,
                element,
                revealed_by,
            } => {
                let content = match element {
                    Element::Rule => SpanContent::Rule,
                    Element::Bullet => SpanContent::Bullet,
                    Element::Checkbox { is_checked } => SpanContent::Checkbox { is_checked },
                    Element::CalloutIcon { kind, has_title } => {
                        self.has_title = has_title;
                        SpanContent::CalloutTitle {
                            number: look.callout_title_number(kind, has_title, None),
                        }
                    }
                    _ => return,
                };
                if matches!(content, SpanContent::Bullet | SpanContent::Checkbox { .. }) {
                    self.marker = Some((range.end, revealed_by.clone()));
                }
                self.covers.push(Cover {
                    range,
                    content,
                    reveal: Some(Reveal::By(revealed_by)),
                });
            }
            Part::Inserted {
                offset,
                element: Element::Inline { element, .. },
                ..
            } => {
                let source = self.covers.last_mut();
                if let Some(source) = source.filter(|cover| cover.range.end == offset) {
                    source.content = SpanContent::Embed {
                        number: look.embed_number(element),
                    };
                }
            }
            Part::Inserted {
                element:
                    Element::FoldButton {
                        kind, is_collapsed, ..
                    },
                ..
            } => {
                let number = look.callout_title_number(kind, self.has_title, Some(is_collapsed));
                let mut covers = self.covers.iter_mut().rev();
                let title =
                    covers.find(|cover| matches!(cover.content, SpanContent::CalloutTitle { .. }));
                if let Some(title) = title {
                    title.content = SpanContent::CalloutTitle { number };
                }
            }
            Part::Inserted {
                offset,
                element: Element::CopyButton { language },
                ..
            } => {
                self.languages.insert(offset, language.into());
            }
            Part::Gap {
                range,
                revealed_inside,
            } => self.gaps.push((range, revealed_inside)),
            Part::Foldable(start) => self.foldable.push(start),
            Part::Table { range, columns } => self.tables.push(Table {
                range,
                columns: columns.iter().copied().map(CellAlignment::from).collect(),
                cells: Vec::new(),
            }),
            Part::Cell(range) => {
                if let Some(table) = self.tables.last_mut() {
                    table.cells.push((range, self.marks.len()));
                }
            }
            Part::Code(code) => self.code.push(code),
            Part::Room { .. } | Part::Inserted { .. } | Part::Link { .. } => {}
        }
    }

    /// Puts one thing in the first line of each source, and nothing in the lines after it. The
    /// sources follow each other.
    fn replace(&mut self, source: &str, drawn: &[Drawn]) {
        let is_drawn = |part: &Range<usize>| {
            let before = drawn.partition_point(|drawn| drawn.range.start <= part.start);
            before > 0 && contains(&drawn[before - 1].range, part)
        };
        self.covers.retain(|cover| !is_drawn(&cover.range));
        self.languages
            .retain(|start, _| !is_drawn(&(*start..*start)));
        (self.code).retain(|code| !code.lines.iter().any(is_drawn));
        for drawn in drawn {
            let Range { start, end } = drawn.range;
            let first = source[start..end].find('\n').map_or(end, |at| start + at);
            let after = (first..end, SpanContent::Hidden);
            for (range, content) in [(start..first, drawn.content), after] {
                if !range.is_empty() {
                    self.covers.push(Cover {
                        range,
                        content,
                        reveal: None,
                    });
                }
            }
            for (at, _) in source[first..end].match_indices('\n') {
                self.lines.entry(first + at + 1).or_default();
            }
            let line = source[..start].rfind('\n').map_or(0, |at| at + 1);
            self.end_boxes(line, source[..end].rfind('\n').map_or(0, |at| at + 1));
            if drawn.is_block {
                for (_, layers) in self.lines.range_mut(line..end) {
                    layers.retain(|layer| !layer.is_code() && !layer.is_table());
                }
            }
        }
        self.covers.sort_by_key(|cover| cover.range.start);
    }

    /// Ends the callouts at the line `first` that end at `last`, which shows no more.
    fn end_boxes(&mut self, first: usize, last: usize) {
        let ending = self.lines.get(&last).cloned().unwrap_or_default();
        let layers = self.lines.entry(first).or_default();
        for (layer, ending) in layers.iter_mut().zip(ending) {
            if let LineLayer::Callout { place, .. } = layer
                && let LineLayer::Callout { place: end, .. } = ending
            {
                *place |= end;
            }
        }
    }

    /// What stands for a source also stands for the syntax in it.
    fn drop_covers_in_embeds(&mut self) {
        self.covers
            .sort_by_key(|cover| (cover.range.start, Reverse(cover.range.end)));
        let mut embed = 0..0;
        self.covers.retain(|cover| {
            if contains(&embed, &cover.range) && embed != cover.range {
                return false;
            }
            if let SpanContent::Embed { .. } = cover.content {
                embed = cover.range.clone();
            }
            true
        });
    }

    /// The fence says the language while it shows, letter by letter as somebody writes it.
    fn drop_shown_languages(&mut self) {
        for (start, language) in &mut self.languages {
            let mut covers = self.covers.iter();
            if covers.all(|cover| cover.range.start != *start) {
                *language = Box::default();
            }
        }
    }

    /// Takes away what the cursor reveals. Of nested ranges only the innermost one counts, unless
    /// the cursor touches what an outer one covers.
    fn reveal(&mut self, cursor: &Range<usize>) {
        let touched: Vec<_> = self
            .covers
            .iter()
            .filter_map(|cover| Some((cover.range.clone(), cover.scope()?.clone())))
            .filter(|(_, scope)| touches(scope, cursor))
            .collect();
        self.covers.retain(|cover| {
            let Some(scope) = cover.scope().filter(|scope| touches(scope, cursor)) else {
                return true;
            };
            let is_throughout = matches!(cover.reveal, Some(Reveal::Throughout(_)));
            if is_throughout || touches(&cover.range, cursor) || !contains(scope, cursor) {
                return false;
            }
            let mut is_innermost = true;
            for (other, other_scope) in &touched {
                if other_scope == scope {
                    if touches(other, cursor) {
                        return false;
                    }
                } else if contains(scope, other_scope) && contains(other_scope, cursor) {
                    is_innermost = false;
                }
            }
            !is_innermost
        });
    }
}

impl Cover {
    fn scope(&self) -> Option<&Range<usize>> {
        match self.reveal.as_ref()? {
            Reveal::By(scope) | Reveal::Throughout(scope) => Some(scope),
        }
    }
}

/// Whether it stands for its source as a whole, so that no part of the source shows it again.
fn is_drawn_once(content: SpanContent) -> bool {
    matches!(
        content,
        SpanContent::Embed { .. } | SpanContent::Added { .. }
    )
}

fn touches(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start <= other.end && other.start <= one.end
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl Painter<'_> {
    /// Widens `range` to the lines of the pieces that it touches, and the blank lines after them.
    pub fn around(&self, range: Range<usize>) -> Range<usize> {
        let range = self.line_start(range.start)..range.end;
        let touched = self.document.pieces_in(range.clone());
        let Range { start, end } = touched.fold(range, |range, piece| {
            let piece = piece.range();
            range.start.min(piece.start)..range.end.max(piece.end)
        });
        let len = self.source.len();
        let mut next = self.document.pieces_in(end..len);
        let next = next.find_map(|piece| {
            let start = piece.range().start;
            (start > end).then_some(start)
        });
        self.line_start(start)..next.map_or(len, |next| self.line_start(next).max(end))
    }

    /// Whether no piece goes over the edges of `range`.
    pub fn has_whole_pieces(&self, range: &Range<usize>) -> bool {
        let inside = range.start..range.end.saturating_sub(1).max(range.start);
        !range.is_empty() && self.around(inside) == *range
    }

    fn line_start(&self, offset: usize) -> usize {
        self.text.line_start_before(offset)
    }

    /// What is in `range`, which [`Self::around`] gave, with the source of formulas, drawings and
    /// tables.
    fn undrawn_parts(&self, range: Range<usize>) -> Parts {
        let mut parts = Parts::default();
        let context = Context {
            toggled: self.toggled,
            callout_types: &self.look.callout_types,
            is_missing: &|_| false,
        };
        visit_parts(
            self.source,
            self.document,
            range.clone(),
            &context,
            &mut |part| parts.add(part, self.look),
        );
        self.add(&range, &mut parts);
        // Both systems draw what stands for a text once in each line of the text.
        parts.covers.retain(|cover| {
            !is_drawn_once(cover.content) || !self.source[cover.range.clone()].contains('\n')
        });
        if let Some(cursor) = &self.cursor {
            parts.reveal(cursor);
            parts.drop_shown_languages();
        }
        parts.drop_covers_in_embeds();
        for (range, inside) in std::mem::take(&mut parts.gaps) {
            let is_revealed =
                (self.cursor.as_ref()).is_some_and(|cursor| contains(&inside, cursor));
            if !is_revealed {
                parts.covers.push(Cover {
                    range,
                    content: SpanContent::Hidden,
                    reveal: None,
                });
            }
        }
        parts
    }

    /// Adds what plugins show in `range`.
    fn add(&self, range: &Range<usize>, parts: &mut Parts) {
        if self.look.is_source {
            return;
        }
        let first = self
            .added
            .partition_point(|(added, _)| added.end <= range.start);
        let added = self.added[first..].iter();
        for (added, part) in added.take_while(|(added, _)| added.start < range.end) {
            match part {
                Added::Class(classes) => {
                    (parts.added).push((added.clone(), self.look.class_layer(classes)));
                }
                Added::Text(runs) => parts.covers.push(Cover {
                    range: added.clone(),
                    content: SpanContent::Added {
                        number: self.look.added_number(runs),
                    },
                    reveal: Some(Reveal::By(added.clone())),
                }),
            }
        }
        parts.marks.extend(parts.added.iter().cloned());
    }

    /// The same with those drawn, where the cursor does not touch them.
    fn parts(&self, range: Range<usize>) -> Parts {
        let mut parts = self.undrawn_parts(range.clone());
        if self.look.is_source {
            parts.covers.clear();
            parts.languages.clear();
            parts.foldable.clear();
            return parts;
        }
        self.draw_sources(range.clone(), &mut parts);
        for cover in &parts.covers {
            if let SpanContent::Embed { .. } = cover.content {
                let layers = parts.lines.entry(self.line_start(cover.range.start));
                let layers = layers.or_default();
                if layers.last() != Some(&LineLayer::Embed) {
                    layers.push(LineLayer::Embed);
                }
            }
        }
        self.hide_folds(range, &mut parts);
        parts
    }

    fn hide_folds(&self, range: Range<usize>, parts: &mut Parts) {
        for fold in self.folds.in_range(range.clone()) {
            let first = self.line_start(fold.start);
            if range.contains(&first) {
                parts.lines.entry(first).or_default();
                parts.folded.insert(first);
            }
            let hidden = self.line_start(fold.start.max(range.start))..fold.end.min(range.end);
            for (at, _) in self.source[hidden.clone()].match_indices('\n') {
                parts.lines.entry(hidden.start + at + 1).or_default();
            }
            parts.lines.entry(hidden.start).or_default();
            parts.covers.push(Cover {
                range: fold.clone(),
                content: SpanContent::Hidden,
                reveal: None,
            });
        }
        parts.covers.sort_by_key(|cover| cover.range.start);
    }

    /// The end of the first line between the fences of a formula, drawing or diagram at `offset`.
    pub fn first_line_in(&self, offset: usize) -> Option<usize> {
        let sources = drawn_sources(self.source, self.document, offset..offset).into_iter();
        let mut ranges = sources.map(|source| source.range);
        let range = ranges.find(|range| range.contains(&offset))?;
        let mut breaks = self.source[range.clone()].match_indices('\n');
        let (_, second) = (breaks.next()?, breaks.next()?);
        Some(range.start + second.0)
    }

    /// The Mermaid diagrams in `range` and where they are.
    pub fn diagrams(&self, range: Range<usize>) -> impl Iterator<Item = (Range<usize>, String)> {
        let sources = drawn_sources(self.source, self.document, range).into_iter();
        sources.filter_map(|source| match source.content {
            DrawnContent::Mermaid(text) => Some((source.range, text)),
            _ => None,
        })
    }

    /// Covers the formulas, drawings and tables that the cursor does not touch, so that an edit never
    /// waits for one. What cannot be drawn keeps its source, and a diagram until it is there.
    fn draw_sources(&self, range: Range<usize>, parts: &mut Parts) {
        let is_touched = |range: &Range<usize>| {
            let places = [self.cursor.as_ref(), self.found];
            places
                .into_iter()
                .flatten()
                .any(|place| touches(range, place))
        };
        let mut drawn = Vec::new();
        for DrawnSource { range, content } in drawn_sources(self.source, self.document, range) {
            if is_touched(&range) {
                continue;
            }
            let (number, is_block) = match content {
                DrawnContent::Drawing(text) => (Some(self.look.drawing_number(text)), true),
                DrawnContent::Mermaid(text) => (self.look.diagram_number(text), true),
                DrawnContent::Formula { text, display } => {
                    let lines = parts.lines.get(&self.line_start(range.start));
                    let around = lines.into_iter().flatten().filter(|line| !line.is_code());
                    let key = FormulaKey {
                        source: text,
                        display,
                        lines: around.copied().collect(),
                    };
                    (self.look.formula_number(key), display == Display::Block)
                }
            };
            drawn.extend(number.map(|number| Drawn {
                range,
                content: SpanContent::Embed { number },
                is_block,
            }));
        }
        parts.replace(self.source, &drawn);

        let tables = std::mem::take(&mut parts.tables).into_iter();
        let tables =
            tables.filter(|table| table.cells.len() <= MOST_CELLS && !is_touched(&table.range));
        let tables = tables.map(|table| Drawn {
            content: SpanContent::Embed {
                number: self.look.table_number(self.table(&table, parts)),
            },
            range: table.range,
            is_block: true,
        });
        let tables: Vec<_> = tables.collect();
        parts.replace(self.source, &tables);
    }

    fn table(&self, table: &Table, parts: &Parts) -> NoteTable {
        let start = self.text.range_to_utf16(&table.range).start;
        let ends = table.cells.iter().skip(1).map(|(_, mark)| *mark);
        let ends = ends.chain([parts.marks.len() - parts.added.len()]);
        let cells = table.cells.iter().zip(ends);
        let cells = cells.map(|((range, first), end)| (range, &parts.marks[*first..end]));
        let cells: Vec<_> = cells.collect();
        let rows = cells
            .chunk_by(|(one, _), (other, _)| !self.source[one.end..other.start].contains('\n'));
        let rows = rows.map(|cells| {
            let layers = parts.lines.get(&self.line_start(cells[0].0.start));
            let layers = layers
                .into_iter()
                .flatten()
                .filter(|layer| layer.is_table());
            let layers: Vec<_> = layers.copied().collect();
            let cells = cells.iter().take(table.columns.len()).map(|(cell, marks)| {
                let text = &self.source[(*cell).clone()];
                let blanks = text.len() - text.trim_start().len();
                let text = text.trim();
                let range = cell.start + blanks..cell.start + blanks + text.len();
                let spans = match text.is_empty() {
                    true => Vec::new(),
                    false => {
                        let covers = &parts.covers;
                        let first = covers.partition_point(|cover| cover.range.start < range.start);
                        let end = covers.partition_point(|cover| cover.range.start < range.end);
                        let marks = [*marks, &parts.added].concat();
                        self.spans(&range, &marks, &covers[first..end], &parts.lines)
                    }
                };
                let is_embed = |span: &NoteSpan| matches!(span.content, SpanContent::Embed { .. });
                let embed = spans.iter().any(is_embed).then_some(LineLayer::Embed);
                NoteCell {
                    start: (self.text.range_to_utf16(&range).start - start) as u32,
                    text: text.to_owned(),
                    spans,
                    line: self.look.line_number(LineKey {
                        layers: layers.iter().copied().chain(embed).collect(),
                        is_hidden: false,
                        button: None,
                    }),
                }
            });
            NoteTableRow {
                cells: cells.collect(),
            }
        });
        let source = &self.source[table.range.clone()];
        let first_line = source.split('\n').next().unwrap_or_default();
        NoteTable {
            first_line: first_line.encode_utf16().count() as u32,
            columns: table.columns.clone(),
            rows: rows.collect(),
        }
    }

    /// What a tap on the character at `offset` does. The cursor goes into syntax that shows, and a
    /// callout folds at its whole title while nobody writes.
    pub fn button_at(&self, offset: usize) -> Option<Button> {
        let parts = self.parts(self.around(offset..offset));
        let on_button = parts.covers.iter().find_map(|cover| {
            if !cover.range.contains(&offset) {
                return None;
            }
            match cover.content {
                SpanContent::Checkbox { is_checked } => {
                    Some(Button::Checkbox(cover.range.clone(), is_checked))
                }
                SpanContent::CalloutTitle { .. } => Some(Button::Fold(cover.range.start)),
                _ => None,
            }
        });
        let on_title = || {
            let line = self.whole_line(self.line_start(offset));
            let mut foldable = parts.foldable.iter().copied();
            let callout = foldable.find(|start| line.contains(start))?;
            self.cursor.is_none().then_some(Button::Fold(callout))
        };
        match on_button.or_else(on_title)? {
            Button::Fold(start) if !parts.foldable.contains(&start) => None,
            button => Some(button),
        }
    }

    /// Where lines start that would be left out without the cursor in them.
    pub fn gap_at_cursor(mut self) -> Option<usize> {
        let cursor = self.cursor.take()?;
        let parts = self.undrawn_parts(self.around(cursor.clone()));
        let gap = parts.covers.iter().find(|cover| {
            cover.content == SpanContent::Hidden
                && cover.range.start < cursor.end
                && cursor.start <= cover.range.end
                && self.source[cover.range.clone()].contains('\n')
        })?;
        Some(gap.range.start)
    }

    /// The callout whose fold hides the text at `offset`.
    pub fn folded_callout_around(&self, offset: usize) -> Option<usize> {
        let parts = self.undrawn_parts(self.around(offset..offset));
        let hides = |cover: &&Cover| {
            cover.content == SpanContent::Hidden
                && cover.range.start < offset
                && offset <= cover.range.end
                && self.source[cover.range.clone()].contains('\n')
        };
        let gap = parts.covers.iter().find(hides)?.range.start;
        let title = self.line_start(gap);
        (parts.foldable.into_iter()).find(|callout| (title..gap).contains(callout))
    }

    /// Where the code starts that the button in the line of `offset` copies.
    pub fn code_block_at(&self, offset: usize) -> Option<usize> {
        let parts = self.parts(self.around(offset..offset));
        let line = self.whole_line(self.line_start(offset));
        parts.languages.range(line).next().map(|(start, _)| *start)
    }

    /// What is in `range`, which [`Self::around`] gave, with the colors of its code.
    pub fn look_at(&self, range: Range<usize>) -> Painted {
        let mut parts = self.parts(range.clone());
        let uncolored = Uncolored {
            ranges: Vec::new(),
            code: std::mem::take(&mut parts.code),
        };
        let tokens = Colored::new(self.text.clone(), uncolored).tokens;
        let tokens = tokens.into_iter();
        (parts.marks).extend(tokens.map(|(range, token)| (range, TextLayer::Token(token))));
        Painted { range, parts }
    }

    /// Like [`Self::look_at`], with the colors that `before` has where nothing else can be right, or
    /// where it would take long to find them again. Returns whether all the colors are right.
    pub fn look_again(
        &self,
        range: Range<usize>,
        before: &Painted,
        moved: Option<&Moved>,
    ) -> (Painted, bool) {
        let same = moved.cloned().unwrap_or_default();
        let mut parts = self.parts(range.clone());
        let lines = parts.code.iter().flat_map(|code| &code.lines);
        let length: usize = lines.map(|line| line.len()).sum();
        if moved.is_some() && length <= MOST_CODE_AT_ONCE {
            return (self.look_at(range), true);
        }
        let has_code = !parts.code.is_empty();
        let marks = before.parts.marks.iter().filter(|_| has_code);
        let tokens = marks.filter(|(_, layer)| matches!(layer, TextLayer::Token(_)));
        let tokens = tokens.map(|(range, token)| (same.range(range), *token));
        (parts.marks).extend(tokens.filter(|(range, _)| !range.is_empty()));
        (Painted { range, parts }, !has_code || moved.is_none())
    }

    pub fn paint(&self, painted: &Painted) -> NotePatch {
        self.patch(painted, painted.range.clone())
    }

    /// The lines of `painted` that changed since `before`, which had the same range, if any. A block of code is one part, and
    /// both systems take long to lay out thousands of lines for each letter.
    pub fn paint_changes(
        &self,
        painted: &Painted,
        before: &Painted,
        moved: Option<&Moved>,
        typed: Option<Range<usize>>,
    ) -> Option<NotePatch> {
        let same = moved.cloned().unwrap_or_default();
        let (new, old) = (&painted.parts, &before.parts);
        let marks = differing(
            new.marks
                .iter()
                .map(|(range, layer)| (range.clone(), *layer)),
            old.marks
                .iter()
                .map(|(range, layer)| (same.range(range), *layer)),
        );
        let covers = differing(
            (new.covers.iter()).map(|cover| (cover.range.clone(), cover.content)),
            (old.covers.iter()).map(|cover| (same.range(&cover.range), cover.content)),
        );
        let line = |(start, layers)| (start..start, layers);
        let lines = differing(
            (new.lines.iter()).map(|(start, layers)| line((*start, layers))),
            (old.lines.iter()).map(|(start, layers)| line((same.offset(*start), layers))),
        );
        let name = |(start, name)| (start..start, name);
        let languages = differing(
            (new.languages.iter()).map(|(start, language)| name((*start, language))),
            (old.languages.iter()).map(|(start, language)| name((same.offset(*start), language))),
        );
        let edited = moved.map(|moved| moved.inserted.clone());
        let written = [edited, typed].into_iter().flatten();
        let written = written.filter(|range| touches(range, &painted.range));
        let fold = |start: &usize| (*start..*start, ());
        let folded = differing(
            new.folded.iter().map(fold),
            (old.folded.iter()).map(|start| fold(&same.offset(*start))),
        );
        let changed = [marks, covers, lines, languages, folded];
        let changed = (changed.into_iter().flatten())
            .chain(written)
            .reduce(union)?;
        let start = self.line_start(changed.start).max(painted.range.start);
        let end = changed.end.min(painted.range.end);
        let end = self.whole_line(self.line_start(end)).end;
        Some(self.patch(painted, start..end.min(painted.range.end)))
    }

    /// `range` has whole lines of `painted`.
    pub fn patch(&self, painted: &Painted, range: Range<usize>) -> NotePatch {
        let units = self.text.range_to_utf16(&range);
        NotePatch {
            start: units.start as u32,
            length: units.len() as u32,
            lines: self.lines(&range, &painted.parts),
            spans: self.spans(
                &range,
                &painted.parts.marks,
                &painted.parts.covers,
                &painted.parts.lines,
            ),
        }
    }

    /// The whole line that starts at `start`, with its break.
    fn whole_line(&self, start: usize) -> Range<usize> {
        let line_break = self.source[start..].find('\n');
        start..line_break.map_or(self.source.len(), |length| start + length + 1)
    }

    fn lines(&self, range: &Range<usize>, parts: &Parts) -> Vec<NoteLines> {
        let mut lines: Vec<NoteLines> = Vec::new();
        let mut covers = parts.covers.iter().peekable();
        let mut active: Vec<&Cover> = Vec::new();
        for (start, layers) in parts.lines.range(range.clone()) {
            let line = self.whole_line(*start);
            active.retain(|cover| cover.range.end > line.start);
            active.extend(iter::from_fn(|| {
                covers.next_if(|cover| cover.range.start < line.end)
            }));
            let text_end = line.start
                + self.source[line.clone()]
                    .trim_end_matches(['\r', '\n'])
                    .len();
            let is_hidden = active.iter().any(|cover| {
                cover.content == SpanContent::Hidden
                    && cover.range.start < line.start
                    && cover.range.end >= text_end
            });
            let mut languages = parts.languages.range(line.clone());
            let button = match parts.folded.contains(start) {
                true => Some(LineButton::Unfold),
                false => (languages.next()).map(|(_, name)| LineButton::Copy(name.clone())),
            };
            let style = self.look.line_number(LineKey {
                layers: layers.clone(),
                is_hidden,
                button,
            });
            if style == 0 {
                continue;
            }
            let units = self.text.range_to_utf16(&line);
            let (start, length) = (units.start as u32, units.len() as u32);
            match lines.last_mut() {
                Some(last) if last.style == style && last.start + last.length == start => {
                    last.length += length;
                }
                _ => lines.push(NoteLines {
                    start,
                    length,
                    style,
                }),
            }
        }
        lines
    }

    fn spans(
        &self,
        range: &Range<usize>,
        marks: &[(Range<usize>, TextLayer)],
        covers: &[Cover],
        lines: &BTreeMap<usize, Vec<LineLayer>>,
    ) -> Vec<NoteSpan> {
        let is_inside = |part: &Range<usize>| part.start < range.end && range.start < part.end;
        let marks = marks.iter().filter(|(mark, _)| is_inside(mark));
        let covers = covers.iter().filter(|cover| is_inside(&cover.range));
        let edges = marks.clone().map(|(mark, _)| mark.clone());
        let edges = edges.chain(covers.clone().map(|cover| cover.range.clone()));
        let line_edges = lines.range(range.clone());
        let edges = edges.chain(line_edges.map(|(start, _)| self.whole_line(*start)));
        let edges = edges.chain([range.clone()]);
        let mut cuts: Vec<usize> = edges
            .flat_map(|edge| [edge.start, edge.end])
            .filter(|cut| (range.start..=range.end).contains(cut))
            .collect();
        cuts.sort_unstable();
        cuts.dedup();

        let mut marks: Vec<_> = marks.enumerate().collect();
        marks.sort_by_key(|(_, (mark, _))| mark.start);
        let mut marks = marks.into_iter().peekable();
        let mut covers = covers.peekable();
        let mut active_marks = Vec::new();
        let mut active_covers: Vec<&Cover> = Vec::new();
        let start = self.line_start(range.start);
        let layers = lines.get(&start).map_or(&[][..], Vec::as_slice);
        let mut line = (self.whole_line(start), layers);
        let mut spans: Vec<NoteSpan> = Vec::with_capacity(cuts.len());
        for cut in cuts.windows(2) {
            let (start, end) = (cut[0], cut[1]);
            if let Some(layers) = lines.get(&start) {
                line = (self.whole_line(start), layers);
            } else if start >= line.0.end {
                line.1 = &[];
            }
            active_marks.retain(|(_, (mark, _)): &(usize, &(Range<usize>, _))| mark.end > start);
            while let Some(mark) = marks.next_if(|(_, (mark, _))| mark.start <= start) {
                let place = active_marks.partition_point(|(index, _)| *index < mark.0);
                active_marks.insert(place, mark);
            }
            active_covers.retain(|cover| cover.range.end > start);
            active_covers.extend(iter::from_fn(|| {
                covers.next_if(|cover| cover.range.start <= start)
            }));

            let mut contents = active_covers.iter().map(|cover| cover.content);
            let is_hidden = contents
                .clone()
                .any(|content| content == SpanContent::Hidden);
            let content = match is_hidden {
                true => SpanContent::Hidden,
                false => contents.next().unwrap_or(SpanContent::Text),
            };
            let is_drawn_once = is_drawn_once(content);
            let key = || TextKey {
                lines: line.1.to_vec(),
                marks: active_marks.iter().map(|(_, (_, layer))| *layer).collect(),
            };
            let style = match is_drawn_once {
                true => 0,
                false => self.look.text_number(key()),
            };
            // Two pictures that are the same can stand next to each other.
            let starts_drawn = is_drawn_once
                && (active_covers.iter())
                    .any(|cover| cover.content == content && cover.range.start == start);
            let content = match content {
                SpanContent::Added { number } => SpanContent::Added {
                    number: self.look.added_text_number(number, key()),
                },
                content => content,
            };
            let units = self.source[start..end].chars().map(char::len_utf16);
            let length = units.sum::<usize>() as u32;
            match spans.last_mut() {
                Some(last) if last.style == style && last.content == content && !starts_drawn => {
                    last.length += length;
                }
                _ => spans.push(NoteSpan {
                    length,
                    style,
                    content,
                }),
            }
        }
        spans
    }
}
