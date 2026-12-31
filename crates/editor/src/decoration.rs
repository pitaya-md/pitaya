use crate::{
    change::{Bias, ChangeSet, EditError},
    selection::Selections,
    snapshot::Snapshot,
    widget::Widget,
};
use gpui::{
    Background, Corners, Edges, Hsla, Pixels, TextAlign, TextStyleRefinement, UnderlineStyle,
};
use std::{cmp::Reverse, ops::Range, sync::Arc};

const CHUNK_LEN: usize = 64;

/// Styles the text of a range. Marks can overlap; a mark from a higher layer, or one that starts
/// later in the same layer, wins where both set a property.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkStyle {
    pub text: TextStyleRefinement,
    /// Rounds the corners of `text.background_color`.
    pub corner_radius: Pixels,
    /// How far the background goes beyond both ends of the text. It takes no room.
    pub outset: Pixels,
    /// A line around the background.
    pub border: Option<Hsla>,
    /// How far the text stands above its row, or below it when negative.
    pub rise: Pixels,
    pub hover: Option<Arc<MarkHover>>,
    /// Says so to screen readers. What a click does is up to [`Editor::on_link_click`].
    ///
    /// [`Editor::on_link_click`]: crate::Editor::on_link_click
    pub is_link: bool,
}

/// What changes while the pointer is on the text of a mark. None of it moves the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MarkHover {
    pub color: Option<Hsla>,
    pub background: Option<Hsla>,
    pub underline: Option<UnderlineStyle>,
}

/// Styles a whole line: the text it holds and the box around it. The box of a second style on the
/// same line goes inside the padding of the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineStyle {
    pub text: TextStyleRefinement,
    /// Each paragraph of a box has a part of its own.
    pub background: Option<Background>,
    pub corner_radii: Corners<Pixels>,
    pub padding: Edges<Pixels>,
    /// A line inside the edge of the background, which takes no room.
    pub border: Option<LineBorder>,
    /// A bar along the leading edge, inside the background and outside the padding.
    pub leading_bar: Option<LeadingBar>,
    /// Extra indentation of the rows after the first when the line wraps.
    pub hanging_indent: Pixels,
    /// The level of the heading that the line is, for screen readers.
    pub heading: Option<usize>,
}

impl LineStyle {
    /// The width of the bar and the padding before the text.
    pub(crate) fn leading_width(&self) -> Pixels {
        self.leading_bar.map_or(Pixels::ZERO, |bar| bar.width) + self.padding.left
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LineBorder {
    pub widths: Edges<Pixels>,
    pub color: Hsla,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LeadingBar {
    pub width: Pixels,
    pub color: Hsla,
}

/// How the lines of a table look.
#[derive(Clone, Debug, PartialEq)]
pub struct TableStyle {
    /// The columns that the table always has. Lines with more cells add to them.
    pub columns: Vec<TextAlign>,
    /// Around the text of every cell.
    pub padding: Edges<Pixels>,
    pub min_column_width: Pixels,
    /// The line below every row but the last.
    pub separator: Option<(Pixels, Hsla)>,
    pub header_background: Option<Hsla>,
    pub row_background: Option<Hsla>,
    /// Behind the row under the pointer, unless it is the header.
    pub row_hover_background: Option<Hsla>,
}

/// What stands in for the text of a replaced range. The caret crosses it in one step.
#[derive(Clone, Debug, PartialEq)]
pub enum Replacement {
    Hidden,
    Inline(Widget),
    /// Blank space up to the hanging indent of the line, at least as wide as a space. It keeps the
    /// first row in line with the rows it wraps to.
    Indent,
    /// Takes the full width. The range must cover whole lines, without the last line break.
    Block(Widget),
    /// Nothing, as [`Hidden`](Self::Hidden), but the caret stops on both sides. For the text that
    /// holds a table together.
    Gap,
}

#[derive(Clone, Debug)]
pub enum DecorationKind {
    Mark(Arc<MarkStyle>),
    /// Applies to the line that starts at the decoration's position.
    Line(Arc<LineStyle>),
    Replace(Replacement),
    /// An element between two characters. The caret at the same position is drawn after the widget
    /// when `side <= 0` and before it otherwise. Widgets at one position are ordered by `side`.
    Inline {
        widget: Widget,
        side: i32,
    },
    /// An element above (`side <= 0`) or below the line that contains the position.
    Block {
        widget: Widget,
        side: i32,
    },
    /// Draws the lines that have cells as the rows of a table.
    Table(Arc<TableStyle>),
    /// A cell of a table: the text between two separators, blanks included. It can be empty.
    Cell,
}

impl DecorationKind {
    pub fn widget(&self) -> Option<&Widget> {
        match self {
            Self::Replace(Replacement::Inline(widget) | Replacement::Block(widget))
            | Self::Inline { widget, .. }
            | Self::Block { widget, .. } => Some(widget),
            Self::Replace(Replacement::Hidden | Replacement::Indent | Replacement::Gap)
            | Self::Mark(_)
            | Self::Line(_)
            | Self::Table(_)
            | Self::Cell => None,
        }
    }
}

impl PartialEq for DecorationKind {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Mark(a), Self::Mark(b)) => Arc::ptr_eq(a, b) || a == b,
            (Self::Line(a), Self::Line(b)) => Arc::ptr_eq(a, b) || a == b,
            (Self::Replace(a), Self::Replace(b)) => a == b,
            (Self::Table(a), Self::Table(b)) => Arc::ptr_eq(a, b) || a == b,
            (Self::Cell, Self::Cell) => true,
            (
                Self::Inline { widget, side },
                Self::Inline {
                    widget: other_widget,
                    side: other_side,
                },
            )
            | (
                Self::Block { widget, side },
                Self::Block {
                    widget: other_widget,
                    side: other_side,
                },
            ) => side == other_side && widget == other_widget,
            _ => false,
        }
    }
}

/// Something drawn on, between or instead of the text of a range. Decorations never change the
/// text, and follow it through edits.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoration {
    range: Range<usize>,
    reveal: Option<Range<usize>>,
    /// Whether only selections that are inside of `reveal` count.
    reveals_inside: bool,
    reveals_nested: bool,
    includes_start: bool,
    includes_end: bool,
    is_alone: bool,
    kind: DecorationKind,
}

impl Decoration {
    fn new(range: Range<usize>, kind: DecorationKind) -> Self {
        Self {
            range,
            reveal: None,
            reveals_inside: false,
            reveals_nested: false,
            includes_start: false,
            includes_end: false,
            is_alone: false,
            kind,
        }
    }

    pub fn mark(range: Range<usize>, style: impl Into<Arc<MarkStyle>>) -> Self {
        Self::new(range, DecorationKind::Mark(style.into()))
    }

    pub fn line(line_start: usize, style: impl Into<Arc<LineStyle>>) -> Self {
        Self::new(line_start..line_start, DecorationKind::Line(style.into()))
    }

    pub fn hide(range: Range<usize>) -> Self {
        Self::new(range, DecorationKind::Replace(Replacement::Hidden))
    }

    pub fn replace(range: Range<usize>, widget: Widget) -> Self {
        Self::new(range, DecorationKind::Replace(Replacement::Inline(widget)))
    }

    pub fn indent(range: Range<usize>) -> Self {
        Self::new(range, DecorationKind::Replace(Replacement::Indent))
    }

    pub fn replace_lines(range: Range<usize>, widget: Widget) -> Self {
        Self::new(range, DecorationKind::Replace(Replacement::Block(widget)))
    }

    pub fn inline(offset: usize, side: i32, widget: Widget) -> Self {
        Self::new(offset..offset, DecorationKind::Inline { widget, side })
    }

    pub fn block_above(offset: usize, widget: Widget) -> Self {
        Self::new(offset..offset, DecorationKind::Block { widget, side: -1 })
    }

    pub fn block_below(offset: usize, widget: Widget) -> Self {
        Self::new(offset..offset, DecorationKind::Block { widget, side: 1 })
    }

    /// Turns the decoration off while a selection touches `range`, so that the source text shows.
    /// Of nested ranges only the innermost around a selection counts, unless the selection touches
    /// what an outer one decorates.
    pub fn revealed_by(self, range: Range<usize>) -> Self {
        Self {
            reveal: Some(range),
            ..self
        }
    }

    /// Draws the lines of `range` that have [cells](Self::cell) as the rows of a table.
    ///
    /// The text of a cell, without the blanks around it, can be edited as any other text. Typing,
    /// deleting and pasting never change what is between the cells, unless the whole table or whole
    /// rows go. Text on the first line before the range stays in front of the table.
    pub fn table(range: Range<usize>, style: impl Into<Arc<TableStyle>>) -> Self {
        Self::new(range, DecorationKind::Table(style.into())).inclusive(true, true)
    }

    /// A cell of the table around it: all text between two separators.
    pub fn cell(range: Range<usize>) -> Self {
        Self::new(range, DecorationKind::Cell).inclusive(true, true)
    }

    /// Leaves text out that holds a table together, such as the line below its header.
    pub fn gap(range: Range<usize>) -> Self {
        Self::new(range, DecorationKind::Replace(Replacement::Gap))
    }

    /// Like [`revealed_by`](Self::revealed_by), but only for a selection that is all in `range`.
    pub fn revealed_inside(self, range: Range<usize>) -> Self {
        Self {
            reveals_inside: true,
            ..self.revealed_by(range)
        }
    }

    /// Like [`revealed_by`](Self::revealed_by), but also for a selection in a range nested in
    /// `range`, so that the text does not move while a caret goes through its line.
    pub fn revealed_throughout(self, range: Range<usize>) -> Self {
        Self {
            reveals_nested: true,
            ..self.revealed_by(range)
        }
    }

    /// Leaves out what lower layers put in these lines: line styles, marks and widgets.
    pub fn alone(self) -> Self {
        Self {
            is_alone: true,
            ..self
        }
    }

    /// Whether text typed at the start or the end of the range becomes part of it. By default it
    /// does not.
    pub fn inclusive(self, start: bool, end: bool) -> Self {
        Self {
            includes_start: start,
            includes_end: end,
            ..self
        }
    }

    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    pub fn reveal_range(&self) -> Option<Range<usize>> {
        self.reveal.clone()
    }

    pub fn kind(&self) -> &DecorationKind {
        &self.kind
    }

    fn is_table(&self) -> bool {
        matches!(self.kind, DecorationKind::Table(_))
    }

    fn start_bias(&self) -> Bias {
        match self.kind {
            DecorationKind::Mark(_) | DecorationKind::Replace(_) if self.includes_start => {
                Bias::Left
            }
            DecorationKind::Mark(_) | DecorationKind::Replace(_) => Bias::Right,
            DecorationKind::Line(_) | DecorationKind::Table(_) | DecorationKind::Cell => Bias::Left,
            DecorationKind::Inline { side, .. } | DecorationKind::Block { side, .. } => {
                if side > 0 { Bias::Right } else { Bias::Left }
            }
        }
    }

    fn extent(&self) -> Range<usize> {
        match &self.reveal {
            Some(reveal) => self.range.start.min(reveal.start)..self.range.end.max(reveal.end),
            None => self.range.clone(),
        }
    }

    fn order(&self) -> (usize, Bias, Reverse<usize>) {
        (self.range.start, self.start_bias(), Reverse(self.range.end))
    }

    fn shift(&self, by: isize) -> Self {
        let shift = |range: &Range<usize>| offset_by(range.start, by)..offset_by(range.end, by);
        Self {
            range: shift(&self.range),
            reveal: self.reveal.as_ref().map(shift),
            ..self.clone()
        }
    }

    /// Follows the text through a change. `None` when the text it belonged to is gone.
    fn map(&self, changes: &ChangeSet) -> Option<Self> {
        let start = changes.map_offset(self.range.start, self.start_bias());
        let range = match self.kind {
            DecorationKind::Mark(_) | DecorationKind::Replace(_) => {
                let end_bias = if self.includes_end {
                    Bias::Right
                } else {
                    Bias::Left
                };
                let end = changes.map_offset(self.range.end, end_bias);
                if start >= end {
                    return None;
                }
                start..end
            }
            DecorationKind::Table(_) | DecorationKind::Cell => {
                let end = changes.map_offset(self.range.end, Bias::Right);
                if start >= end && matches!(self.kind, DecorationKind::Table(_)) {
                    return None;
                }
                start..end.max(start)
            }
            DecorationKind::Line(_) => {
                if changes.joins_at(self.range.start) {
                    return None;
                }
                start..start
            }
            DecorationKind::Inline { .. } | DecorationKind::Block { .. } => {
                if changes.surrounds(self.range.start) {
                    return None;
                }
                start..start
            }
        };
        let reveal = self.reveal.as_ref().map(|reveal| {
            changes.map_offset(reveal.start, Bias::Left)
                ..changes.map_offset(reveal.end, Bias::Right)
        });
        Some(Self {
            range,
            reveal,
            ..self.clone()
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DecorationError {
    #[error(transparent)]
    InvalidRange(#[from] EditError),
    #[error("a mark or a replacement needs text to cover, but {0:?} is empty")]
    Empty(Range<usize>),
    #[error("offset {0} is not the start of a line")]
    NotLineStart(usize),
}

/// A sorted, immutable set of decorations made for one snapshot. Cloning is constant time. An edit
/// rewrites only the chunks it touches and shifts the rest.
#[derive(Clone, Debug)]
pub struct DecorationSet {
    chunks: Arc<[Chunk]>,
    /// Whether a decoration may be [`alone`](Decoration::alone).
    has_alone: bool,
    /// Whether a decoration may be a [`table`](Decoration::table).
    has_tables: bool,
    base: Snapshot,
}

#[derive(Clone, Debug)]
struct Chunk {
    items: Arc<[Decoration]>,
    shift: isize,
    /// Covers the ranges of the items.
    range: Range<usize>,
    /// Covers the ranges and the reveal ranges of the items.
    extent: Range<usize>,
}

impl Chunk {
    fn new(items: Vec<Decoration>) -> Option<Self> {
        let first = items.first()?;
        let mut range = first.range();
        let mut extent = first.extent();
        for item in &items[1..] {
            range.end = range.end.max(item.range.end);
            let item = item.extent();
            extent = extent.start.min(item.start)..extent.end.max(item.end);
        }
        Some(Self {
            items: items.into(),
            shift: 0,
            range,
            extent,
        })
    }

    fn last_start(&self) -> usize {
        self.items.last().map_or(self.range.start, |last| {
            offset_by(last.range.start, self.shift)
        })
    }

    fn iter(&self) -> impl Iterator<Item = DecorationRef<'_>> {
        self.items.iter().map(|decoration| DecorationRef {
            decoration,
            shift: self.shift,
        })
    }
}

/// A decoration of a set, at its current position.
#[derive(Clone, Copy, Debug)]
pub struct DecorationRef<'a> {
    decoration: &'a Decoration,
    shift: isize,
}

impl<'a> DecorationRef<'a> {
    pub fn range(&self) -> Range<usize> {
        offset_by(self.decoration.range.start, self.shift)
            ..offset_by(self.decoration.range.end, self.shift)
    }

    pub fn reveal_range(&self) -> Option<Range<usize>> {
        let reveal = self.decoration.reveal.as_ref()?;
        Some(offset_by(reveal.start, self.shift)..offset_by(reveal.end, self.shift))
    }

    pub fn kind(&self) -> &'a DecorationKind {
        &self.decoration.kind
    }

    pub(crate) fn is_alone(&self) -> bool {
        self.decoration.is_alone
    }

    pub fn to_decoration(&self) -> Decoration {
        self.decoration.shift(self.shift)
    }

    fn order(&self) -> (usize, Bias, Reverse<usize>) {
        let (start, bias, Reverse(end)) = self.decoration.order();
        (
            offset_by(start, self.shift),
            bias,
            Reverse(offset_by(end, self.shift)),
        )
    }
}

impl PartialEq for DecorationRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.range() == other.range()
            && self.reveal_range() == other.reveal_range()
            && self.is_alone() == other.is_alone()
            && self.kind() == other.kind()
    }
}

impl DecorationSet {
    pub fn new(
        base: &Snapshot,
        decorations: impl IntoIterator<Item = Decoration>,
    ) -> Result<Self, DecorationError> {
        let items = decorations
            .into_iter()
            .map(|decoration| validate(base, decoration))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            has_alone: items.iter().any(|item| item.is_alone),
            has_tables: items.iter().any(Decoration::is_table),
            chunks: chunk(items),
            base: base.clone(),
        })
    }

    pub fn empty(base: &Snapshot) -> Self {
        Self {
            chunks: Arc::default(),
            has_alone: false,
            has_tables: false,
            base: base.clone(),
        }
    }

    /// The snapshot the positions refer to.
    pub fn base(&self) -> &Snapshot {
        &self.base
    }

    pub fn len(&self) -> usize {
        self.chunks.iter().map(|chunk| chunk.items.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.chunks.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = DecorationRef<'_>> {
        self.chunks.iter().flat_map(Chunk::iter)
    }

    /// The decorations that overlap or touch `range`, in order.
    pub fn touching(&self, range: Range<usize>) -> impl Iterator<Item = DecorationRef<'_>> {
        let end = self
            .chunks
            .partition_point(|chunk| chunk.range.start <= range.end);
        self.chunks[..end]
            .iter()
            .filter(move |chunk| chunk.range.end >= range.start)
            .flat_map(Chunk::iter)
            .filter(move |item| touches(&item.range(), &range))
    }

    pub(crate) fn filter(&self, keep: impl Fn(Range<usize>) -> bool) -> Self {
        let kept = self.iter().filter(|decoration| keep(decoration.range()));
        Self {
            chunks: chunk(kept.map(|decoration| decoration.to_decoration()).collect()),
            has_alone: self.has_alone,
            has_tables: self.has_tables,
            base: self.base.clone(),
        }
    }

    /// The decorations that overlap or touch `range`, without those that `selections` reveal.
    pub fn active(
        &self,
        range: Range<usize>,
        selections: &Selections,
    ) -> impl Iterator<Item = DecorationRef<'_>> {
        self.touching(range)
            .filter(|decoration| !self.is_revealed(decoration, selections))
    }

    /// Like [`active`](Self::active), or all of them when there are no selections.
    pub(crate) fn active_for<'a>(
        &'a self,
        range: Range<usize>,
        selections: Option<&'a Selections>,
    ) -> impl Iterator<Item = DecorationRef<'a>> {
        self.touching(range).filter(move |decoration| {
            selections.is_none_or(|selections| !self.is_revealed(decoration, selections))
        })
    }

    pub(crate) fn has_tables(&self) -> bool {
        self.has_tables
    }

    pub(crate) fn has_alone(&self) -> bool {
        self.has_alone
    }

    /// The decorations that are turned off because of `selections`.
    pub fn revealed(&self, selections: &Selections) -> impl Iterator<Item = DecorationRef<'_>> {
        selections.iter().flat_map(move |selection| {
            let selected = selection.range();
            self.revealed_by(selected.clone())
                .filter(move |decoration| self.is_revealed_by(decoration, &selected))
        })
    }

    fn is_revealed(&self, decoration: &DecorationRef, selections: &Selections) -> bool {
        decoration.decoration.reveal.is_some()
            && selections
                .iter()
                .any(|selection| self.is_revealed_by(decoration, &selection.range()))
    }

    fn is_revealed_by(&self, decoration: &DecorationRef, selected: &Range<usize>) -> bool {
        let Some(scope) = decoration.reveal_range() else {
            return false;
        };
        let is_outside = decoration.decoration.reveals_inside && !contains(&scope, selected);
        if is_outside || !touches(&scope, selected) {
            return false;
        }
        if decoration.decoration.reveals_nested
            || touches(&decoration.range(), selected)
            || !contains(&scope, selected)
        {
            return true;
        }
        let mut is_innermost = true;
        for other in self.revealed_by(selected.clone()) {
            let Some(other_scope) = other.reveal_range() else {
                continue;
            };
            if other_scope == scope {
                if touches(&other.range(), selected) {
                    return true;
                }
            } else if contains(&scope, &other_scope) && contains(&other_scope, selected) {
                is_innermost = false;
            }
        }
        is_innermost
    }

    /// The decorations whose reveal range overlaps or touches `range`.
    fn revealed_by(&self, range: Range<usize>) -> impl Iterator<Item = DecorationRef<'_>> {
        self.chunks
            .iter()
            .filter(move |chunk| chunk.extent.start <= range.end && chunk.extent.end >= range.start)
            .flat_map(Chunk::iter)
            .filter(move |item| {
                item.reveal_range()
                    .is_some_and(|reveal| touches(&reveal, &range))
            })
    }

    /// Follows the text through `changes`, which must lead from [`DecorationSet::base`] to `new_base`.
    pub fn map(&self, changes: &ChangeSet, new_base: &Snapshot) -> Self {
        let mut chunks = Vec::with_capacity(self.chunks.len());
        for chunk in self.chunks.iter() {
            let edits = changes.edits();
            let first = edits.partition_point(|edit| edit.range.end < chunk.extent.start);
            let is_touched = edits
                .get(first)
                .is_some_and(|edit| edit.range.start <= chunk.extent.end);
            if is_touched {
                let mut items = chunk
                    .items
                    .iter()
                    .filter_map(|item| item.shift(chunk.shift).map(changes))
                    .collect::<Vec<_>>();
                items.sort_by_key(Decoration::order);
                chunks.extend(Chunk::new(items));
            } else {
                let start = changes.map_offset(chunk.extent.start, Bias::Left);
                let by = start as isize - chunk.extent.start as isize;
                chunks.push(Chunk {
                    items: chunk.items.clone(),
                    shift: chunk.shift + by,
                    range: offset_by(chunk.range.start, by)..offset_by(chunk.range.end, by),
                    extent: start..offset_by(chunk.extent.end, by),
                });
            }
        }
        let is_sorted = chunks.windows(2).all(|pair| {
            let last = pair[0].iter().last().map(|item| item.order());
            let first = pair[1].iter().next().map(|item| item.order());
            last <= first
        });
        let chunks = if is_sorted {
            chunks.into()
        } else {
            chunk(
                chunks
                    .iter()
                    .flat_map(|chunk| chunk.items.iter().map(|item| item.shift(chunk.shift)))
                    .collect(),
            )
        };
        Self {
            chunks,
            has_alone: self.has_alone,
            has_tables: self.has_tables,
            base: new_base.clone(),
        }
    }

    /// Replaces the decorations that start in `range`. The end of the range counts only at the end
    /// of the text. Costs little when the range is small, however large the set is.
    pub fn splice(
        &self,
        range: Range<usize>,
        decorations: impl IntoIterator<Item = Decoration>,
    ) -> Result<Self, DecorationError> {
        self.base.check_range(&range)?;
        let is_after =
            |start: usize| start > range.end || start == range.end && start < self.base.len();
        let first = self
            .chunks
            .partition_point(|chunk| chunk.last_start() < range.start);
        let mut last = first;
        while self
            .chunks
            .get(last)
            .is_some_and(|chunk| !is_after(chunk.range.start))
        {
            last += 1;
        }
        let mut items = decorations
            .into_iter()
            .map(|decoration| validate(&self.base, decoration))
            .collect::<Result<Vec<_>, _>>()?;
        let has_alone = self.has_alone || items.iter().any(|item| item.is_alone);
        let has_tables = self.has_tables || items.iter().any(Decoration::is_table);
        let kept = |chunk: &Chunk| {
            chunk
                .iter()
                .map(|item| item.to_decoration())
                .collect::<Vec<_>>()
        };
        items.extend(
            self.chunks[first..last]
                .iter()
                .flat_map(kept)
                .filter(|item| item.range.start < range.start || is_after(item.range.start)),
        );
        while items.len() < CHUNK_LEN / 2
            && let Some(next) = self.chunks.get(last)
        {
            items.extend(kept(next));
            last += 1;
        }
        let spliced = chunk(items);
        Ok(Self {
            chunks: self.chunks[..first]
                .iter()
                .chain(spliced.iter())
                .chain(&self.chunks[last..])
                .cloned()
                .collect(),
            has_alone,
            has_tables,
            base: self.base.clone(),
        })
    }

    /// Compares two sets for the same text. Skips the chunks that both share.
    pub(crate) fn difference<'a>(&'a self, other: &'a Self) -> Difference<'a> {
        let is_shared =
            |(a, b): &(&Chunk, &Chunk)| Arc::ptr_eq(&a.items, &b.items) && a.shift == b.shift;
        let before = self.chunks.iter().zip(other.chunks.iter());
        let before = before.take_while(is_shared).count();
        let (left, right) = (&self.chunks[before..], &other.chunks[before..]);
        let after = left.iter().rev().zip(right.iter().rev());
        let after = after.take_while(is_shared).count();
        let mut left = left[..left.len() - after]
            .iter()
            .flat_map(Chunk::iter)
            .peekable();
        let mut right = right[..right.len() - after]
            .iter()
            .flat_map(Chunk::iter)
            .peekable();

        let mut difference = Difference::default();
        loop {
            match (left.peek(), right.peek()) {
                (Some(a), Some(b)) if a == b => {
                    left.next();
                    right.next();
                }
                (Some(a), b) if b.is_none_or(|b| a.order() <= b.order()) => {
                    difference.removed.push(*a);
                    left.next();
                }
                (_, Some(b)) => {
                    difference.added.push(*b);
                    right.next();
                }
                (_, None) => return difference,
            }
        }
    }
}

/// The decorations that only one of two sets has.
#[derive(Default)]
pub(crate) struct Difference<'a> {
    pub removed: Vec<DecorationRef<'a>>,
    pub added: Vec<DecorationRef<'a>>,
}

fn validate(base: &Snapshot, decoration: Decoration) -> Result<Decoration, DecorationError> {
    let range = &decoration.range;
    base.check_range(range)?;
    if let Some(reveal) = &decoration.reveal {
        base.check_range(reveal)?;
    }
    match decoration.kind {
        DecorationKind::Mark(_) | DecorationKind::Replace(_) | DecorationKind::Table(_)
            if range.is_empty() =>
        {
            Err(DecorationError::Empty(range.clone()))
        }
        DecorationKind::Line(_) if base.line_start(base.row_at(range.start)) != range.start => {
            Err(DecorationError::NotLineStart(range.start))
        }
        _ => Ok(decoration),
    }
}

fn chunk(mut items: Vec<Decoration>) -> Arc<[Chunk]> {
    items.sort_by_key(Decoration::order);
    let mut chunks = Vec::with_capacity(items.len().div_ceil(CHUNK_LEN));
    let mut items = items.into_iter();
    while let Some(chunk) = Chunk::new(items.by_ref().take(CHUNK_LEN).collect()) {
        chunks.push(chunk);
    }
    chunks.into()
}

fn touches(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start <= b.end && b.start <= a.end
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

fn offset_by(offset: usize, by: isize) -> usize {
    offset.saturating_add_signed(by)
}
