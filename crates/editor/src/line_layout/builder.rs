use super::{
    Cell, CellKind, Fragment, LineLayout, Piece, PlacedWidget, Row, RunHover, RunStyle, TextBox,
    WidgetRequest, WidgetSlot,
};
use crate::{
    decoration::{DecorationKind, LineStyle, MarkStyle, Replacement},
    display::{Display, LayerId, LineSpan, Replaced, WidgetSizes},
    table::TableRow,
    widget::Widget,
};
use gpui::{
    Bounds, Pixels, Point, Refineable, Size, StrikethroughStyle, TextAlign, TextRun, TextStyle,
    TextStyleRefinement, UnderlineStyle, WindowTextSystem, point, px, size,
};
use icu_segmenter::LineSegmenter;
use smallvec::SmallVec;
use std::{ops::Range, sync::Arc};
use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};
use unicode_segmentation::UnicodeSegmentation;

const OBJECT_REPLACEMENT: char = '\u{FFFC}';
/// What stands in for a widget next to text, so that a line does not break between the two.
const BEFORE_TEXT: char = '(';
const AFTER_TEXT: char = ')';

enum RunKind {
    Text,
    Tab,
    Indent,
    Widget {
        index: usize,
        slot: WidgetSlot,
        after_caret: bool,
    },
}

struct Run {
    range: Range<usize>,
    shown: Range<usize>,
    style: usize,
    kind: RunKind,
}

struct Mark<'a> {
    range: Range<usize>,
    style: &'a MarkStyle,
}

struct InlineWidget<'a> {
    offset: usize,
    side: i32,
    widget: &'a Widget,
    layer: LayerId,
}

/// The cells of a line and how wide the columns are.
pub(crate) struct TableLine<'a> {
    pub row: &'a TableRow,
    pub widths: &'a [Pixels],
}

/// What the decorations of a line do to it.
struct Looks<'a> {
    marks: Vec<Mark<'a>>,
    inline: Vec<InlineWidget<'a>>,
    replaced: Vec<Replaced<'a>>,
    /// Above and below the line.
    blocks: Vec<InlineWidget<'a>>,
    line_styles: SmallVec<[Arc<LineStyle>; 1]>,
}

impl<'a> Looks<'a> {
    fn new(display: &'a Display, line: &Range<usize>, composition: &'a MarkStyle) -> Self {
        let mut looks = Self {
            marks: Vec::new(),
            inline: Vec::new(),
            replaced: display.replacements(line.clone()),
            blocks: Vec::new(),
            line_styles: SmallVec::new(),
        };
        for decoration in display.active(line.clone()) {
            let (range, layer) = (decoration.range, decoration.layer);
            match decoration.kind {
                DecorationKind::Mark(style) => looks.marks.push(Mark { range, style }),
                DecorationKind::Line(style) if range.start == line.start => {
                    looks
                        .line_styles
                        .push(display.line_style(style).into_owned());
                }
                DecorationKind::Line(_)
                | DecorationKind::Replace(_)
                | DecorationKind::Table(_)
                | DecorationKind::Cell => {}
                DecorationKind::Inline { widget, side } => looks.inline.push(InlineWidget {
                    offset: range.start,
                    side: *side,
                    widget,
                    layer,
                }),
                DecorationKind::Block { widget, side } => looks.blocks.push(InlineWidget {
                    offset: range.start,
                    side: *side,
                    widget,
                    layer,
                }),
            }
        }
        looks
            .inline
            .sort_by_key(|widget| (widget.offset, widget.side));
        let replaced = &looks.replaced;
        looks.blocks.retain(|block| {
            !replaced.iter().any(|replaced| {
                replaced.range.start < block.offset && block.offset < replaced.range.end
            })
        });
        looks.blocks.sort_by_key(|block| block.side);
        looks.marks.extend(
            display
                .compositions
                .iter()
                .filter(|range| range.start < line.end && range.end > line.start)
                .map(|range| Mark {
                    range: range.clone(),
                    style: composition,
                }),
        );
        looks
    }
}

fn composition_style() -> MarkStyle {
    MarkStyle {
        text: TextStyleRefinement {
            underline: Some(UnderlineStyle {
                thickness: px(1.),
                ..UnderlineStyle::default()
            }),
            ..TextStyleRefinement::default()
        },
        ..MarkStyle::default()
    }
}

/// Lays out one line. `measure` is called once per widget, in the order of
/// [`LineLayout::widgets`].
pub(crate) fn layout_line(
    display: &Display,
    line: &LineSpan,
    table: Option<&TableLine>,
    text_system: &WindowTextSystem,
    measure: &mut dyn FnMut(WidgetRequest) -> Size<Pixels>,
) -> LineLayout {
    let composition = composition_style();
    let looks = Looks::new(display, &line.range, &composition);
    let base_style = display.line_text_style(&looks.line_styles);
    let column = Column::new(display, &looks.line_styles);
    let (above, below) = {
        let first_below = looks.blocks.partition_point(|block| block.side <= 0);
        looks.blocks.split_at(first_below)
    };
    let mut builder = LineBuilder::new(
        display,
        &line.range,
        text_system,
        measure,
        column,
        &base_style,
    );
    builder.measure_blocks(above);
    let above = builder.widget_sizes.clone();
    let mut layout = if let Some(table) = table {
        let mut layout = builder.empty();
        let place = Column::new(display, &looks.line_styles);
        let cells = CellsBuilder {
            display,
            looks: &looks,
            base_style: &base_style,
            place,
            text_system,
        };
        cells.lay_out(table, &mut layout, measure);
        layout
    } else {
        builder.collect_runs(&base_style, &looks.marks, &looks.inline, &looks.replaced);
        builder.finish()
    };
    let column = Column::new(display, &looks.line_styles);
    let mut builder = LineBuilder::new(
        display,
        &line.range,
        text_system,
        measure,
        column,
        &base_style,
    );
    builder.measure_blocks(below);
    let below = builder.widget_sizes;
    layout.line_styles = looks.line_styles;

    let top: Pixels = above.iter().map(|size| size.height).sum();
    layout.offset_vertically(top);
    let mut y = Pixels::ZERO;
    for (index, size) in above.into_iter().enumerate() {
        layout.widgets[index].bounds = Bounds::new(point(Pixels::ZERO, y), size);
        y += size.height;
    }
    y = layout.text_box.bottom();
    for size in below {
        let bounds = Bounds::new(point(Pixels::ZERO, y), size);
        layout.widgets.push(PlacedWidget { bounds });
        y += size.height;
    }
    layout.height = y;
    layout
}

/// Lays out the cells of a row, each as a paragraph of its own.
struct CellsBuilder<'a> {
    display: &'a Display,
    looks: &'a Looks<'a>,
    base_style: &'a TextStyle,
    /// The space for the whole table.
    place: Column,
    text_system: &'a WindowTextSystem,
}

impl CellsBuilder<'_> {
    fn cell(
        &self,
        range: &Range<usize>,
        column: Column,
        measure: &mut dyn FnMut(WidgetRequest) -> Size<Pixels>,
    ) -> LineLayout {
        let looks = self.looks;
        let mut builder = LineBuilder::new(
            self.display,
            range,
            self.text_system,
            measure,
            column,
            self.base_style,
        );
        builder.collect_runs(
            self.base_style,
            &looks.marks,
            &looks.inline,
            &looks.replaced,
        );
        builder.finish()
    }

    fn lay_out(
        &self,
        table: &TableLine,
        layout: &mut LineLayout,
        measure: &mut dyn FnMut(WidgetRequest) -> Size<Pixels>,
    ) {
        let (row, place) = (table.row, &self.place);
        let line = row.line.start;
        let padding = row.style.padding;
        let mut left = place.left + place.hanging_indent;
        let prefix = row.prefix();
        if !prefix.is_empty() {
            let column = Column {
                left: place.left,
                top: place.top + padding.top,
                hanging_indent: place.hanging_indent,
                ..*place
            };
            let cell = self.cell(&prefix, column, measure);
            let right = cell.rows.last().map_or(left, |row| row.x.end);
            left = left.max(right);
            layout.push_column(cell, prefix.start - line, place.left..left);
        }
        let start = left;
        for (index, cell) in row.cells.iter().enumerate() {
            let width = table.widths.get(index).copied();
            let width = width.unwrap_or(row.style.min_column_width);
            let align = row.style.columns.get(index).copied();
            let column = Column {
                left: left + padding.left,
                right: left + width - padding.right,
                top: place.top + padding.top,
                bottom: place.bottom + padding.bottom,
                hanging_indent: Pixels::ZERO,
                align: align.unwrap_or(TextAlign::Left),
            };
            let laid_out = self.cell(&cell.text, column, measure);
            layout.push_column(laid_out, cell.text.start - line, left..left + width);
            left += width;
        }
        let width: Pixels = table.widths.iter().copied().sum();
        let background = match row.is_first() {
            true => row.style.header_background,
            false => row.style.row_background,
        };
        let hover = row.style.row_hover_background.filter(|_| !row.is_first());
        let height = layout.height - place.top - place.bottom;
        let area = Bounds::new(point(start, place.top), size(width, height));
        layout.row_background = background.map(|color| (area, color));
        layout.row_hover = hover.map(|color| (area, color));
        if let Some((thickness, color)) = row.style.separator.filter(|_| !row.is_last()) {
            let top = layout.height - place.bottom;
            let area = Bounds::new(point(start, top), size(width, thickness));
            layout.separator = Some((area, color));
            layout.height += thickness;
        }
        layout.text_box = Bounds::new(
            Point::default(),
            size(self.display.wrap_width, layout.height),
        );
    }
}

/// How much space the cells of a row ask for.
pub(crate) struct MeasuredCells {
    /// The widths of the text when it does not wrap.
    pub widths: Arc<[Pixels]>,
    /// The width that there is for the whole table.
    pub available: Pixels,
    /// Whether the widths stay as they are while the text and its decorations do.
    pub is_final: bool,
}

pub(crate) fn measure_cells(
    display: &Display,
    row: &TableRow,
    sizes: &WidgetSizes,
    text_system: &WindowTextSystem,
) -> MeasuredCells {
    let composition = composition_style();
    let looks = Looks::new(display, &row.line, &composition);
    let base_style = display.line_text_style(&looks.line_styles);
    let place = Column::new(display, &looks.line_styles);
    let mut is_final = true;
    let mut measure = |request: WidgetRequest| {
        is_final = false;
        let known = sizes.get(&(request.layer, request.widget.key().clone()));
        known.copied().unwrap_or_else(|| request.widget.estimate())
    };
    let widths = row.cells.iter().map(|cell| {
        if cell.text.is_empty() {
            return Pixels::ZERO;
        }
        let column = Column::new(display, &looks.line_styles);
        let mut builder = LineBuilder::new(
            display,
            &cell.text,
            text_system,
            &mut measure,
            column,
            &base_style,
        );
        builder.collect_runs(&base_style, &looks.marks, &looks.inline, &looks.replaced);
        builder.unwrapped_width()
    });
    MeasuredCells {
        widths: widths.collect(),
        available: (place.right - place.left - place.hanging_indent).max(px(1.)),
        is_final,
    }
}

/// The horizontal space rows can use.
struct Column {
    left: Pixels,
    right: Pixels,
    top: Pixels,
    bottom: Pixels,
    hanging_indent: Pixels,
    align: TextAlign,
}

impl Column {
    fn new(display: &Display, line_styles: &[Arc<LineStyle>]) -> Self {
        let mut column = Self {
            left: Pixels::ZERO,
            right: display.wrap_width,
            top: Pixels::ZERO,
            bottom: Pixels::ZERO,
            hanging_indent: Pixels::ZERO,
            align: TextAlign::Left,
        };
        for style in line_styles {
            column.left += style.leading_width();
            column.right -= style.padding.right;
            column.top += style.padding.top;
            column.bottom += style.padding.bottom;
            column.hanging_indent += style.hanging_indent;
        }
        column.align = display.line_text_style(line_styles).text_align;
        column
    }

    fn row_left(&self, row: usize) -> Pixels {
        if row == 0 {
            self.left
        } else {
            self.left + self.hanging_indent
        }
    }

    fn row_width(&self, row: usize) -> Pixels {
        (self.right - self.row_left(row)).max(px(1.))
    }
}

fn resolve_style(
    text: &TextStyle,
    background: Option<TextBox>,
    display: &Display,
    text_system: &WindowTextSystem,
) -> RunStyle {
    let font_size = text.font_size.to_pixels(display.rem_size);
    let font_id = text_system.resolve_font(&text.font());
    let ascent = text_system.ascent(font_id, font_size);
    let descent = text_system.descent(font_id, font_size).abs();
    let line_height = text.line_height_in_pixels(display.rem_size);
    let leading = (line_height - ascent - descent) / 2.;
    let above = (ascent + leading).round();
    RunStyle {
        font_size,
        background,
        rise: Pixels::ZERO,
        underline: text.underline.map(|underline| UnderlineStyle {
            color: Some(underline.color.unwrap_or(text.color)),
            ..underline
        }),
        strikethrough: text.strikethrough.map(|strikethrough| StrikethroughStyle {
            color: Some(strikethrough.color.unwrap_or(text.color)),
            ..strikethrough
        }),
        ascent,
        descent,
        above,
        below: line_height - above,
        text: text.clone(),
        hover: None,
    }
}

struct LineBuilder<'a> {
    display: &'a Display,
    /// The part of the text that is laid out.
    line: &'a Range<usize>,
    text_system: &'a WindowTextSystem,
    measure: &'a mut dyn FnMut(WidgetRequest) -> Size<Pixels>,
    column: Column,
    /// The text to shape, with one character standing in for each widget.
    shown: String,
    runs: Vec<Run>,
    styles: Vec<RunStyle>,
    widget_sizes: Vec<Size<Pixels>>,
}

impl<'a> LineBuilder<'a> {
    fn new(
        display: &'a Display,
        line: &'a Range<usize>,
        text_system: &'a WindowTextSystem,
        measure: &'a mut dyn FnMut(WidgetRequest) -> Size<Pixels>,
        column: Column,
        base_style: &TextStyle,
    ) -> Self {
        Self {
            display,
            line,
            text_system,
            measure,
            column,
            shown: String::new(),
            runs: Vec::new(),
            styles: vec![resolve_style(base_style, None, display, text_system)],
            widget_sizes: Vec::new(),
        }
    }

    fn measure_widget(
        &mut self,
        widget: &Widget,
        layer: LayerId,
        range: Range<usize>,
        slot: WidgetSlot,
        style: usize,
    ) -> usize {
        let (available_width, text_style) = match slot {
            WidgetSlot::Inline => (self.column.row_width(0), &self.styles[style].text),
            WidgetSlot::Block if range.is_empty() => {
                (self.display.wrap_width, &self.display.style.text)
            }
            WidgetSlot::Block => (self.column.row_width(0), &self.display.style.text),
        };
        let size = (self.measure)(WidgetRequest {
            widget,
            layer,
            range,
            slot,
            available_width,
            text_style,
        });
        self.widget_sizes.push(size);
        self.widget_sizes.len() - 1
    }

    fn measure_blocks(&mut self, blocks: &[InlineWidget]) {
        for block in blocks {
            let range = block.offset..block.offset;
            self.measure_widget(block.widget, block.layer, range, WidgetSlot::Block, 0);
        }
    }

    fn push_widget(
        &mut self,
        widget: &Widget,
        layer: LayerId,
        range: Range<usize>,
        slot: WidgetSlot,
        after_caret: bool,
        style: usize,
    ) {
        let index = self.measure_widget(widget, layer, range.clone(), slot, style);
        let start = self.shown.len();
        self.shown.push(match slot {
            WidgetSlot::Inline if !range.is_empty() => OBJECT_REPLACEMENT,
            WidgetSlot::Inline if after_caret => AFTER_TEXT,
            WidgetSlot::Inline => BEFORE_TEXT,
            WidgetSlot::Block => OBJECT_REPLACEMENT,
        });
        self.runs.push(Run {
            range: self.relative(range),
            shown: start..self.shown.len(),
            style,
            kind: RunKind::Widget {
                index,
                slot,
                after_caret,
            },
        });
    }

    fn push_indent(&mut self, range: Range<usize>, style: usize) {
        let start = self.shown.len();
        self.shown.push(' ');
        self.runs.push(Run {
            range: self.relative(range),
            shown: start..self.shown.len(),
            style,
            kind: RunKind::Indent,
        });
    }

    fn push_text(&mut self, range: Range<usize>, style: usize) {
        let start = self.shown.len();
        for chunk in self.display.text.rope_slice(range.clone()).chunks() {
            self.shown.push_str(chunk);
        }
        let range = self.relative(range);
        let mut from = start;
        while from < self.shown.len() {
            let (to, kind) = match self.shown[from..].find('\t') {
                Some(0) => (from + 1, RunKind::Tab),
                Some(len) => (from + len, RunKind::Text),
                None => (self.shown.len(), RunKind::Text),
            };
            self.runs.push(Run {
                range: range.start + from - start..range.start + to - start,
                shown: from..to,
                style,
                kind,
            });
            from = to;
        }
    }

    fn relative(&self, range: Range<usize>) -> Range<usize> {
        range.start - self.line.start..range.end - self.line.start
    }

    /// Walks the line once and splits it wherever its look changes.
    fn collect_runs(
        &mut self,
        base_style: &TextStyle,
        marks: &[Mark],
        inline: &[InlineWidget],
        replaced: &[Replaced],
    ) {
        let line = self.line.clone();
        let mut boundaries = marks
            .iter()
            .flat_map(|mark| [mark.range.start, mark.range.end])
            .chain(replaced.iter().map(|replaced| replaced.range.start))
            .chain(inline.iter().map(|widget| widget.offset))
            .filter(|offset| line.contains(offset))
            .chain([line.end])
            .collect::<Vec<_>>();
        boundaries.sort_unstable();
        boundaries.dedup();
        let mut boundaries = boundaries.into_iter().peekable();

        let mut starting = (0..marks.len()).collect::<Vec<_>>();
        starting.sort_by_key(|index| marks[*index].range.start);
        let mut starting = starting.into_iter().peekable();
        let mut active = SmallVec::<[usize; 8]>::new();
        let mut style = 0;

        let mut inline = inline.iter().peekable();
        let mut replaced = replaced.iter().peekable();
        let mut offset = line.start;
        loop {
            while let Some(widget) = inline.next_if(|widget| widget.offset <= offset) {
                if widget.offset == offset {
                    let range = offset..offset;
                    let after_caret = widget.side > 0;
                    self.push_widget(
                        widget.widget,
                        widget.layer,
                        range,
                        WidgetSlot::Inline,
                        after_caret,
                        style,
                    );
                }
            }
            if offset >= line.end {
                break;
            }
            while replaced
                .next_if(|replaced| replaced.range.end <= offset)
                .is_some()
            {}
            let hidden = replaced.next_if(|replaced| replaced.range.start <= offset);
            // A mark that starts with a widget is of the text that the widget replaces.
            let starts_by = |start| start < offset || (start == offset && hidden.is_none());
            let active_before = active.len();
            active.retain(|index| marks[*index].range.end > offset);
            let mut changed = active.len() != active_before;
            while let Some(index) = starting.next_if(|index| starts_by(marks[*index].range.start)) {
                if marks[index].range.end > offset {
                    active.push(index);
                    changed = true;
                }
            }
            if changed {
                active.sort_unstable();
                style = self.push_style(base_style, active.iter().map(|index| &marks[*index]));
            }
            if let Some(hidden) = hidden {
                let range = offset..hidden.range.end.min(line.end);
                offset = range.end;
                match hidden.replacement {
                    Replacement::Hidden | Replacement::Gap => {}
                    Replacement::Indent => self.push_indent(range, style),
                    Replacement::Inline(widget) => {
                        self.push_widget(
                            widget,
                            hidden.layer,
                            range,
                            WidgetSlot::Inline,
                            false,
                            style,
                        );
                    }
                    Replacement::Block(widget) => {
                        self.push_widget(
                            widget,
                            hidden.layer,
                            range,
                            WidgetSlot::Block,
                            false,
                            style,
                        );
                    }
                }
                continue;
            }
            while boundaries.next_if(|boundary| *boundary <= offset).is_some() {}
            let end = boundaries.peek().copied().unwrap_or(line.end);
            self.push_text(offset..end, style);
            offset = end;
        }
    }

    fn push_style<'b>(
        &mut self,
        base_style: &TextStyle,
        marks: impl ExactSizeIterator<Item = &'b Mark<'b>>,
    ) -> usize {
        if marks.len() == 0 {
            return 0;
        }
        let mut text = base_style.clone();
        let mut background = None;
        let mut rise = Pixels::ZERO;
        let mut hover = None;
        for Mark { range, style } in marks {
            text.refine(&style.text);
            let text_box = |color| TextBox {
                color,
                corner_radius: style.corner_radius,
                outset: style.outset,
                border: style.border,
            };
            if let Some(color) = style.text.background_color {
                background = Some(text_box(color));
            }
            if style.rise != Pixels::ZERO {
                rise = style.rise;
            }
            if let Some(look) = &style.hover {
                hover = Some((range, look, look.background.map(text_box)));
            }
        }
        let mut style = resolve_style(&text, background, self.display, self.text_system);
        style.rise = rise;
        style.hover = hover.map(|(range, look, hovered)| {
            let color = look.color.unwrap_or(text.color);
            let underline = look.underline.or(text.underline);
            let line = self.line;
            Box::new(RunHover {
                mark: self.relative(range.start.max(line.start)..range.end.min(line.end)),
                color,
                background: hovered.or(background),
                underline: underline.map(|underline| UnderlineStyle {
                    color: Some(underline.color.unwrap_or(color)),
                    ..underline
                }),
            })
        });
        self.styles.push(style);
        self.styles.len() - 1
    }

    /// The size of each widget is known, but not its place.
    fn unplaced_widgets(&self) -> Vec<PlacedWidget> {
        self.widget_sizes
            .iter()
            .map(|size| PlacedWidget {
                bounds: Bounds::new(Point::default(), *size),
            })
            .collect()
    }

    /// A layout without rows.
    fn empty(&self) -> LineLayout {
        LineLayout {
            len: self.line.len(),
            styles: Vec::new(),
            pieces: Vec::new(),
            cells: Vec::with_capacity(self.shown.len()),
            fragments: Vec::new(),
            rows: Vec::new(),
            widgets: self.unplaced_widgets(),
            line_styles: SmallVec::new(),
            text_box: Bounds::default(),
            height: Pixels::ZERO,
            base_level: Level::ltr(),
            has_rtl: false,
            columns: SmallVec::new(),
            separator: None,
            row_background: None,
            row_hover: None,
        }
    }

    /// Shapes the text without breaking it into rows.
    fn shaped(&mut self) -> LineLayout {
        let bidi = has_rtl(&self.shown).then(|| BidiInfo::new(&self.shown, None));
        let base_level = bidi
            .as_ref()
            .and_then(|bidi| bidi.paragraphs.first())
            .map_or(Level::ltr(), |paragraph| paragraph.level);
        let levels = bidi.map(|bidi| bidi.levels);
        if let Some(levels) = &levels {
            self.split_runs_by_level(levels);
        }
        let mut layout = LineLayout {
            base_level,
            has_rtl: levels.is_some(),
            ..self.empty()
        };
        self.shape(&mut layout, levels.as_deref());
        layout
    }

    fn finish(mut self) -> LineLayout {
        let mut layout = self.shaped();
        self.break_rows(&mut layout);
        self.place_rows(&mut layout);
        layout.styles = self.styles;
        layout
    }

    fn unwrapped_width(mut self) -> Pixels {
        self.shaped().cells.iter().map(Cell::width).sum()
    }

    fn split_runs_by_level(&mut self, levels: &[Level]) {
        let runs = std::mem::take(&mut self.runs);
        for run in runs {
            if !matches!(run.kind, RunKind::Text) {
                self.runs.push(run);
                continue;
            }
            let mut from = run.shown.start;
            while from < run.shown.end {
                let to = (from + 1..run.shown.end)
                    .find(|index| levels[*index] != levels[from])
                    .unwrap_or(run.shown.end);
                let shift = run.range.start;
                self.runs.push(Run {
                    range: shift + from - run.shown.start..shift + to - run.shown.start,
                    shown: from..to,
                    style: run.style,
                    kind: RunKind::Text,
                });
                from = to;
            }
        }
    }

    fn shape(&self, layout: &mut LineLayout, levels: Option<&[Level]>) {
        let level_at = |index: usize| levels.map_or(Level::ltr(), |levels| levels[index]);
        let mut clusters = Vec::new();
        let mut first = 0;
        while let Some(run) = self.runs.get(first) {
            let level = level_at(run.shown.start);
            let cell = |kind, width| Cell {
                range: run.range.clone(),
                x: Pixels::ZERO..width,
                style: run.style,
                kind,
                piece: None,
                shown: run.shown.clone(),
                level,
            };
            match run.kind {
                RunKind::Text => {
                    let font_size = self.styles[run.style].font_size;
                    let len = self.runs[first..]
                        .iter()
                        .take_while(|run| {
                            matches!(run.kind, RunKind::Text)
                                && self.styles[run.style].font_size == font_size
                                && level_at(run.shown.start) == level
                        })
                        .count();
                    self.shape_piece(layout, first..first + len, level, &mut clusters);
                    first += len;
                    continue;
                }
                RunKind::Tab => layout.cells.push(cell(CellKind::Tab, Pixels::ZERO)),
                RunKind::Indent => layout.cells.push(cell(CellKind::Indent, Pixels::ZERO)),
                RunKind::Widget {
                    index,
                    slot,
                    after_caret,
                } => layout.cells.push(cell(
                    CellKind::Widget {
                        index,
                        slot,
                        after_caret,
                    },
                    self.widget_sizes[index].width,
                )),
            }
            first += 1;
        }
    }

    fn shape_piece(
        &self,
        layout: &mut LineLayout,
        runs: Range<usize>,
        level: Level,
        clusters: &mut Vec<Cluster>,
    ) {
        let runs = &self.runs[runs];
        let start = runs[0].shown.start;
        let text = &self.shown[start..runs[runs.len() - 1].shown.end];
        let font_size = self.styles[runs[0].style].font_size;
        let text_runs = runs
            .iter()
            .map(|run| TextRun {
                len: run.shown.len(),
                font: self.styles[run.style].text.font(),
                ..TextRun::default()
            })
            .collect::<SmallVec<[TextRun; 4]>>();
        let shaped = self
            .text_system
            .layout_line(text, font_size, &text_runs, None);
        collect_clusters(&shaped, clusters);

        let piece = layout.pieces.len();
        let first_cell = layout.cells.len();
        let mut runs_at_start = runs.iter().peekable();
        let mut current = &runs[0];
        let mut push_cell = |grapheme: Range<usize>, x: Range<Pixels>| {
            let index = start + grapheme.start;
            while let Some(run) = runs_at_start.next_if(|run| run.shown.start <= index) {
                current = run;
            }
            let last_index = start + grapheme.end;
            let last = if last_index <= current.shown.end {
                current
            } else {
                runs.iter()
                    .find(|run| last_index <= run.shown.end)
                    .unwrap_or(current)
            };
            let is_space = text[grapheme].chars().all(char::is_whitespace);
            layout.cells.push(Cell {
                range: current.range.start + index - current.shown.start
                    ..last.range.start + last_index - last.shown.start,
                x,
                style: current.style,
                kind: if is_space {
                    CellKind::Space
                } else {
                    CellKind::Text
                },
                piece: Some(piece),
                shown: index..last_index,
                level,
            });
        };
        if text.is_ascii() {
            let graphemes = (0..text.len()).map(|index| index..index + 1);
            place_graphemes(graphemes, clusters, level, &mut push_cell);
        } else {
            let graphemes = text
                .grapheme_indices(true)
                .map(|(index, grapheme)| index..index + grapheme.len());
            place_graphemes(graphemes, clusters, level, &mut push_cell);
        }
        debug_assert!(layout.cells.len() > first_cell);
        layout.pieces.push(Piece {
            layout: shaped,
            shown_start: start,
            styles: runs
                .iter()
                .map(|run| (run.shown.start - start, run.style))
                .collect(),
        });
    }

    /// Decides which cells go on which row, in text order.
    fn break_rows(&self, layout: &mut LineLayout) {
        let tab_width = self.tab_width();
        let cells = &mut layout.cells;
        let total: Pixels = cells.iter().map(Cell::width).sum();
        let has_stops = cells
            .iter()
            .any(|cell| matches!(cell.kind, CellKind::Tab | CellKind::Indent));
        let mut starts: SmallVec<[usize; 4]> = SmallVec::from_slice(&[0]);
        let wraps = self.display.wraps();
        if (wraps && total > self.column.row_width(0)) || has_stops {
            let mut breaks = LineSegmenter::new_for_non_complex_scripts(Default::default())
                .segment_str(&self.shown)
                .peekable();
            let mut candidate = 0;
            let mut x = Pixels::ZERO;
            let mut index = 0;
            while index < cells.len() {
                let row_start = starts[starts.len() - 1];
                while breaks
                    .next_if(|position| *position < cells[index].shown.start)
                    .is_some()
                {}
                if breaks.peek() == Some(&cells[index].shown.start) {
                    candidate = index;
                }
                match cells[index].kind {
                    CellKind::Tab => {
                        let width = tab_width - px(f32::from(x) % f32::from(tab_width));
                        cells[index].x = Pixels::ZERO..width;
                    }
                    CellKind::Indent => {
                        let width = (self.column.hanging_indent - x).max(self.width_of(' '));
                        cells[index].x = Pixels::ZERO..width;
                    }
                    CellKind::Text | CellKind::Space | CellKind::Widget { .. } => {}
                }
                let width = cells[index].width();
                let overflows = wraps
                    && x + width > self.column.row_width(starts.len() - 1)
                    && !cells[index].is_blank()
                    && index > row_start;
                if overflows {
                    let start = if candidate > row_start {
                        candidate
                    } else {
                        index
                    };
                    starts.push(start);
                    x = cells[start..index].iter().map(Cell::width).sum();
                    continue;
                }
                x += width;
                index += 1;
            }
        }
        let ends = starts[1..].iter().copied().chain([cells.len()]);
        layout.rows = starts
            .iter()
            .zip(ends)
            .map(|(start, end)| Row {
                cells: *start..end,
                fragments: 0..0,
                top: Pixels::ZERO,
                height: Pixels::ZERO,
                baseline: Pixels::ZERO,
                x: Pixels::ZERO..Pixels::ZERO,
            })
            .collect();
    }

    /// Orders the cells of every row from left to right and stacks the rows.
    fn place_rows(&self, layout: &mut LineLayout) {
        let mut top = self.column.top;
        for (row_index, row) in layout.rows.iter_mut().enumerate() {
            let cells = &mut layout.cells[row.cells.clone()];
            let trailing_blanks = cells
                .iter()
                .rev()
                .take_while(|cell| cell.is_blank())
                .count();
            let content_len = cells.len() - trailing_blanks;
            if layout.has_rtl {
                for cell in &mut cells[content_len..] {
                    cell.level = layout.base_level;
                }
            }

            let mut groups = SmallVec::<[Range<usize>; 4]>::new();
            for index in 0..cells.len() {
                match groups.last_mut() {
                    Some(group)
                        if cells[index].piece.is_some()
                            && cells[index].piece == cells[group.start].piece
                            && cells[index].level == cells[group.start].level =>
                    {
                        group.end = index + 1;
                    }
                    _ => groups.push(index..index + 1),
                }
            }
            let order = if layout.has_rtl {
                let levels = groups
                    .iter()
                    .map(|group| cells[group.start].level)
                    .collect::<SmallVec<[Level; 4]>>();
                BidiInfo::reorder_visual(&levels)
            } else {
                (0..groups.len()).collect()
            };

            // Blanks at the end of a row hang outside the column, unless the text scrolls there.
            let hanging = if self.display.wraps() {
                content_len..cells.len()
            } else {
                cells.len()..cells.len()
            };
            let width: Pixels = cells.iter().map(Cell::width).sum();
            let blank_width: Pixels = cells[hanging.clone()].iter().map(Cell::width).sum();
            let free = self.column.row_width(row_index) - (width - blank_width);
            let start = self.column.row_left(row_index)
                + match (self.column.align, layout.base_level.is_rtl()) {
                    (TextAlign::Left, true) => free - blank_width,
                    (TextAlign::Left, false) => Pixels::ZERO,
                    (TextAlign::Center, _) => free / 2.,
                    (TextAlign::Right, _) => free,
                };
            let first_fragment = layout.fragments.len();
            let mut x = start;
            for group in order {
                let group = &mut cells[groups[group].clone()];
                let (first, last) = (&group[0], &group[group.len() - 1]);
                let left = first.x.start.min(last.x.start);
                let right = first.x.end.max(last.x.end);
                if let Some(piece) = first.piece {
                    let piece_start = layout.pieces[piece].shown_start;
                    layout.fragments.push(Fragment {
                        piece,
                        text: first.shown.start - piece_start..last.shown.end - piece_start,
                        offset: x - left,
                    });
                }
                for cell in group {
                    cell.x = cell.x.start - left + x..cell.x.end - left + x;
                }
                x += right - left;
            }
            row.fragments = first_fragment..layout.fragments.len();
            let row_left = self.column.row_left(row_index);
            let row_right = row_left + self.column.row_width(row_index);
            for cell in &mut cells[hanging] {
                cell.x =
                    cell.x.start.clamp(row_left, row_right)..cell.x.end.clamp(row_left, row_right);
            }
            row.x = if self.display.wraps() {
                start.max(row_left)..x.min(row_right).max(start)
            } else {
                start..x
            };

            self.size_row(row, cells);
            row.top = top;
            top += row.height;
            for cell in cells {
                if let CellKind::Widget { index, .. } = cell.kind {
                    let size = self.widget_sizes[index];
                    let center = row.top + row.baseline - self.styles[cell.style].middle();
                    let y = (center - size.height / 2.).max(row.top);
                    layout.widgets[index].bounds = Bounds::new(point(cell.x.start, y), size);
                }
            }
        }
        layout.height = top + self.column.bottom;
        layout.text_box = Bounds::new(
            Point::default(),
            size(self.display.wrap_width, layout.height),
        );
    }

    fn size_row(&self, row: &mut Row, cells: &[Cell]) {
        if let [cell] = cells
            && let CellKind::Widget {
                index,
                slot: WidgetSlot::Block,
                ..
            } = cell.kind
        {
            row.height = self.widget_sizes[index].height;
            row.baseline = row.height / 2. + self.styles[cell.style].middle();
            return;
        }
        let mut above = self.styles[0].above;
        let mut below = self.styles[0].below;
        let mut previous_style = 0;
        for cell in cells {
            let style = &self.styles[cell.style];
            if let CellKind::Widget { index, .. } = cell.kind {
                let half = self.widget_sizes[index].height / 2.;
                above = above.max((half + style.middle()).ceil());
                below = below.max((half - style.middle()).ceil());
            } else if cell.style != previous_style {
                above = above.max(style.above);
                below = below.max(style.below);
                previous_style = cell.style;
            }
        }
        row.height = above + below;
        row.baseline = above;
    }

    fn tab_width(&self) -> Pixels {
        (self.width_of('0') * f32::from(self.display.style.tab_size)).max(px(1.))
    }

    fn width_of(&self, character: char) -> Pixels {
        let style = &self.styles[0];
        let font_id = self.text_system.resolve_font(&style.text.font());
        self.text_system
            .layout_width(font_id, style.font_size, character)
    }
}

impl RunStyle {
    /// How far the middle of the line height is above the baseline.
    fn middle(&self) -> Pixels {
        (self.above - self.below) / 2.
    }
}

/// Whether some of the text runs from right to left.
pub(crate) fn has_rtl(text: &str) -> bool {
    text.bytes().any(|byte| byte >= 0xD6)
        && text.chars().any(|character| {
            matches!(
                bidi_class(character),
                BidiClass::R
                    | BidiClass::AL
                    | BidiClass::RLE
                    | BidiClass::RLO
                    | BidiClass::RLI
                    | BidiClass::FSI
            )
        })
}

/// The glyphs that stand for the text from `index` up to the next cluster.
struct Cluster {
    index: usize,
    x: Range<Pixels>,
}

/// Lists the clusters of a shaped line in text order. Accents may be drawn over the neighbors of
/// their letter, but the extents of clusters never overlap.
///
/// The width of a shaped line counts the spaces that hang to the left of its origin, which is where
/// Core Text puts the last spaces of right-to-left text.
fn collect_clusters(layout: &gpui::LineLayout, clusters: &mut Vec<Cluster>) {
    clusters.clear();
    let glyphs = || layout.runs.iter().flat_map(|run| run.glyphs.iter());
    let left = glyphs()
        .next()
        .map_or(Pixels::ZERO, |glyph| glyph.position.x.min(Pixels::ZERO));
    let ends = glyphs()
        .skip(1)
        .map(|glyph| glyph.position.x)
        .chain([left + layout.width]);
    clusters.extend(glyphs().zip(ends).map(|(glyph, end)| Cluster {
        index: glyph.index,
        x: glyph.position.x..end.max(glyph.position.x),
    }));
    if !clusters.is_sorted_by_key(|cluster| cluster.index) {
        clusters.sort_by_key(|cluster| cluster.index);
    }
    clusters.dedup_by(|next, kept| {
        let same = next.index == kept.index;
        if same {
            kept.x = kept.x.start.min(next.x.start)..kept.x.end.max(next.x.end);
        }
        same
    });
    for index in 1..clusters.len() {
        let (before, after) = (clusters[index - 1].x.start, clusters[index].x.start);
        if before <= after {
            clusters[index - 1].x.end = after;
        } else {
            clusters[index].x.end = before;
        }
    }
}

/// Gives every grapheme its horizontal extent. Graphemes that share a cluster, such as the letters
/// of a ligature, divide its width evenly.
fn place_graphemes(
    graphemes: impl Iterator<Item = Range<usize>>,
    clusters: &[Cluster],
    level: Level,
    push: &mut impl FnMut(Range<usize>, Range<Pixels>),
) {
    let mut clusters = clusters.iter().peekable();
    let mut shared = SmallVec::<[Range<usize>; 4]>::new();
    let mut extent = Pixels::ZERO..Pixels::ZERO;
    let mut flush = |shared: &mut SmallVec<[Range<usize>; 4]>, extent: &Range<Pixels>| {
        let count = shared.len();
        let width = (extent.end - extent.start) / count.max(1) as f32;
        for (index, grapheme) in shared.drain(..).enumerate() {
            let slot = if level.is_rtl() {
                count - 1 - index
            } else {
                index
            };
            let start = extent.start + width * slot as f32;
            push(grapheme, start..start + width);
        }
    };
    for grapheme in graphemes {
        let mut own: Option<Range<Pixels>> = None;
        while let Some(cluster) = clusters.next_if(|cluster| cluster.index < grapheme.end) {
            own = Some(match own {
                Some(own) => own.start.min(cluster.x.start)..own.end.max(cluster.x.end),
                None => cluster.x.clone(),
            });
        }
        if let Some(own) = own {
            flush(&mut shared, &extent);
            extent = own;
        }
        shared.push(grapheme);
    }
    flush(&mut shared, &extent);
}
