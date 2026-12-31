use crate::{
    display::{Display, LayerId, LineSpan, WidgetSizes},
    height_map::HeightMap,
    line_layout::{LineLayout, TableLine, WidgetRequest, WidgetSlot, layout_line},
    selection::Selections,
    table::ColumnWidths,
    view::Editor,
    widget::WidgetContext,
};
use gpui::{
    AnyElement, App, AvailableSpace, ElementId, Entity, Pixels, Refineable, Size,
    TextStyleRefinement, Window, WindowTextSystem, point, px, size,
};
use rustc_hash::FxHashMap;
use std::{collections::VecDeque, rc::Rc, sync::Arc};

/// Lines beyond which an upward or downward scroll jumps by estimated heights instead of laying
/// out everything in between.
const MAX_EXACT_SCROLL_VIEWPORTS: f32 = 8.;
/// How far from the middle the caret goes before the text scrolls, when it stays there.
const CENTER_REACH: Pixels = px(48.);

/// A line and the distance from the top of the editor to its top.
#[derive(Clone, Debug)]
pub(crate) struct VisibleLine {
    pub span: LineSpan,
    pub y: Pixels,
    pub layout: Arc<LineLayout>,
}

/// The line at the top of the editor and where its top is. The position is relative to a line, so
/// measuring lines above it never moves the text on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollPosition {
    pub row: usize,
    pub y: Pixels,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ScrollRequest {
    By(Pixels),
    /// Distance from the top of the document.
    To(Pixels),
    /// Scrolls as little as needed to show the caret at an offset.
    Show(usize),
}

/// The element of a widget, which lives for one frame.
pub(crate) struct WidgetElement {
    layer: LayerId,
    key: ElementId,
    text_style: TextStyleRefinement,
    element: AnyElement,
}

impl WidgetElement {
    /// Runs `f` with element ids that are unique to the widget and with the style of the text
    /// around it.
    pub fn update<R>(
        &mut self,
        window: &mut Window,
        f: impl FnOnce(&mut AnyElement, &mut Window) -> R,
    ) -> R {
        window.with_element_namespace(("decoration-layer", self.layer.0), |window| {
            window.with_element_namespace(self.key.clone(), |window| {
                window.with_text_style(Some(self.text_style.clone()), |window| {
                    f(&mut self.element, window)
                })
            })
        })
    }
}

pub(crate) struct Viewport {
    pub lines: Vec<VisibleLine>,
    /// The widgets of each line, in the order of [`LineLayout::widgets`].
    pub widgets: Vec<Vec<WidgetElement>>,
    pub scroll: ScrollPosition,
    pub measured: Vec<((LayerId, ElementId), Size<Pixels>)>,
    /// How wide the text of the cells is in rows that were not measured before.
    pub cell_widths: Vec<(usize, Arc<[Pixels]>)>,
}

/// What laying out a viewport reads from the editor.
pub(crate) struct ViewportInput {
    pub editor: Entity<Editor>,
    pub display: Display,
    pub selections: Selections,
    pub heights: HeightMap,
    /// The sizes from earlier frames, when there are tables.
    pub widget_sizes: Option<WidgetSizes>,
    pub scroll: ScrollPosition,
    pub request: Option<ScrollRequest>,
    pub height: Pixels,
    /// How much of the height something covers, from the top.
    pub covered_top: Pixels,
    /// Whether the caret stays in the middle.
    pub centers_caret: bool,
    /// The space below the last line, which scrolls with the text.
    pub space_below: Pixels,
    /// The distance from the left edge of the editor to the text column.
    pub column_left: Pixels,
    pub is_reading: bool,
}

struct LaidOutLine {
    span: LineSpan,
    layout: Arc<LineLayout>,
    widgets: Vec<WidgetElement>,
}

struct ViewportBuilder<'a> {
    input: ViewportInput,
    text_system: Rc<WindowTextSystem>,
    laid_out: FxHashMap<usize, LaidOutLine>,
    measured: Vec<((LayerId, ElementId), Size<Pixels>)>,
    column_widths: ColumnWidths,
    window: &'a mut Window,
    cx: &'a mut App,
}

impl Viewport {
    /// Lays out the lines that are visible once the pending scroll request is applied.
    pub fn new(input: ViewportInput, window: &mut Window, cx: &mut App) -> Self {
        let mut scroll = input.scroll;
        let request = input.request;
        let mut builder = ViewportBuilder {
            text_system: window.text_system().clone(),
            input,
            laid_out: FxHashMap::default(),
            measured: Vec::new(),
            column_widths: ColumnWidths::default(),
            window,
            cx,
        };
        match request {
            Some(ScrollRequest::By(delta)) => scroll = builder.scroll_by(scroll, delta),
            Some(ScrollRequest::To(top)) => scroll = builder.scroll_to(top),
            Some(ScrollRequest::Show(_)) | None => {}
        }
        let mut lines = builder.fill(scroll);
        if let Some(ScrollRequest::Show(offset)) = request
            && let Some(scroll) = builder.scroll_to_show(&lines, offset)
        {
            lines = builder.fill(scroll);
        }
        builder.finish(lines)
    }
}

impl ViewportBuilder<'_> {
    /// Lays out the line `row` is drawn in and returns its first row.
    fn line(&mut self, row: usize) -> usize {
        let span = self.input.display.line_at(row);
        let first = span.rows.start;
        if self.laid_out.contains_key(&first) {
            return first;
        }
        let Self {
            input,
            text_system,
            measured,
            column_widths,
            window,
            cx,
            ..
        } = self;
        let table_row = input.display.table_row(first);
        let widths = table_row.as_ref().zip(input.widget_sizes.as_ref());
        let widths = widths.map(|(row, sizes)| {
            column_widths.of(&input.display, row, &input.heights, sizes, text_system)
        });
        let table = table_row.as_ref().zip(widths.as_ref());
        let table = table.map(|(row, widths)| TableLine { row, widths });
        let mut widgets = Vec::new();
        let mut measure = |request: WidgetRequest| {
            let context = WidgetContext {
                editor: input.editor.clone(),
                is_selected: input.selections.iter().any(|selection| {
                    let selection = selection.range();
                    selection.start <= request.range.start
                        && request.range.end <= selection.end
                        && !selection.is_empty()
                }),
                is_reading: input.is_reading,
                range: request.range,
                available_width: request.available_width,
                text_style: request.text_style.clone(),
            };
            let available = match request.slot {
                WidgetSlot::Inline => size(AvailableSpace::MaxContent, AvailableSpace::MaxContent),
                WidgetSlot::Block => size(
                    AvailableSpace::Definite(request.available_width),
                    AvailableSpace::MaxContent,
                ),
            };
            let mut widget = WidgetElement {
                layer: request.layer,
                key: request.widget.key().clone(),
                element: request.widget.render(&context, window, cx),
                text_style: context.text_style.subtract(&TextStyleRefinement::default()),
            };
            let element_size = widget.update(window, |element, window| {
                element.layout_as_root(available, window, cx)
            });
            measured.push(((widget.layer, widget.key.clone()), element_size));
            widgets.push(widget);
            element_size
        };
        let layout = Arc::new(layout_line(
            &input.display,
            &span,
            table.as_ref(),
            text_system,
            &mut measure,
        ));
        self.laid_out.insert(
            first,
            LaidOutLine {
                span,
                layout,
                widgets,
            },
        );
        first
    }

    fn height(&self, line: usize) -> Pixels {
        self.laid_out[&line].layout.height
    }

    fn next_row(&self, line: usize) -> Option<usize> {
        let next = self.laid_out[&line].span.rows.end;
        (next < self.input.display.text.line_count()).then_some(next)
    }

    /// The space above the first line, which scrolls with the text.
    fn space_above(&self) -> Pixels {
        self.input.covered_top + self.input.display.style.padding.top
    }

    fn scroll_by(&mut self, scroll: ScrollPosition, delta: Pixels) -> ScrollPosition {
        if delta.abs() < self.input.height * MAX_EXACT_SCROLL_VIEWPORTS {
            return ScrollPosition {
                y: scroll.y - delta,
                ..scroll
            };
        }
        let top = self.input.heights.top(scroll.row) + self.space_above() - scroll.y;
        self.scroll_to(top + delta)
    }

    fn scroll_to(&mut self, top: Pixels) -> ScrollPosition {
        let top = top.max(Pixels::ZERO) - self.space_above();
        let (row, _) = self.input.heights.row_at(top);
        let row = self.input.display.line_at(row).rows.start;
        ScrollPosition {
            row,
            y: self.input.heights.top(row) - top,
        }
    }

    /// Lays out lines around a scroll position until the viewport is full, without scrolling past
    /// either end of the document.
    fn fill(&mut self, scroll: ScrollPosition) -> VecDeque<(usize, Pixels)> {
        let last_row = self.input.display.text.line_count() - 1;
        let first_row = self.input.display.first_row();
        let first = self.line(scroll.row.clamp(first_row, last_row));
        let mut lines = VecDeque::from([(first, scroll.y)]);
        self.fill_upward(&mut lines);
        self.fill_downward(&mut lines);
        let (last, y) = lines[lines.len() - 1];
        let gap = self.input.height - self.input.space_below - (y + self.height(last));
        if gap > Pixels::ZERO && self.next_row(last).is_none() {
            shift(&mut lines, gap);
            self.fill_upward(&mut lines);
        }
        lines.retain(|(line, y)| {
            *y < self.input.height && *y + self.laid_out[line].layout.height > Pixels::ZERO
        });
        if lines.is_empty() {
            lines.push_back((last, y));
        }
        lines
    }

    fn fill_upward(&mut self, lines: &mut VecDeque<(usize, Pixels)>) {
        while let Some((first, y)) = lines.front().copied()
            && y > Pixels::ZERO
        {
            if first <= self.input.display.first_row() {
                let excess = y - self.space_above();
                if excess > Pixels::ZERO {
                    shift(lines, -excess);
                }
                break;
            }
            let previous = self.line(first - 1);
            lines.push_front((previous, y - self.height(previous)));
        }
    }

    fn fill_downward(&mut self, lines: &mut VecDeque<(usize, Pixels)>) {
        while let Some((last, y)) = lines.back().copied() {
            let bottom = y + self.height(last);
            if bottom >= self.input.height {
                break;
            }
            let Some(next) = self.next_row(last) else {
                break;
            };
            let next = self.line(next);
            lines.push_back((next, bottom));
        }
    }

    /// The scroll position that shows the caret at `offset`, or `None` when it is visible already.
    fn scroll_to_show(
        &mut self,
        lines: &VecDeque<(usize, Pixels)>,
        offset: usize,
    ) -> Option<ScrollPosition> {
        let row = self.input.display.text.row_at(offset);
        let line = self.line(row);
        let start = self.laid_out[&line].span.range.start;
        let affinity = self
            .input
            .selections
            .iter()
            .find(|selection| selection.head == offset)
            .map_or(crate::Bias::Right, |selection| selection.affinity);
        let caret = self.laid_out[&line].layout.caret(offset - start, affinity);
        let caret_row = &self.laid_out[&line].layout.rows[caret.row];
        let (top, height) = (caret_row.top, caret_row.height);
        let covered = self.input.covered_top;
        let free = self.input.height - covered - height;
        let least = height.min(free / 2.).max(px(0.));
        // How near to an edge the caret may be before the text scrolls, and where it is then.
        let (reach, margin) = if self.input.centers_caret {
            let middle = (self.input.height - covered) / 2. - CENTER_REACH;
            let margin = middle.min(free / 2.).max(least);
            (margin, margin)
        } else {
            (px(0.), least)
        };

        let visible_y = lines
            .iter()
            .find_map(|(visible, y)| (*visible == line).then_some(*y));
        let is_above = match visible_y {
            Some(y) if y + top < covered + reach => true,
            Some(y) if y + top + height > self.input.height - reach => false,
            Some(_) => return None,
            None => line < lines[0].0,
        };
        Some(ScrollPosition {
            row: line,
            y: if is_above {
                covered + margin - top
            } else {
                self.input.height - margin - height - top
            },
        })
    }

    fn finish(mut self, lines: VecDeque<(usize, Pixels)>) -> Viewport {
        let (row, y) = lines[0];
        let (visible, widgets) = lines
            .into_iter()
            .filter_map(|(line, y)| {
                let line = self.laid_out.remove(&line)?;
                let visible = VisibleLine {
                    span: line.span,
                    y,
                    layout: line.layout,
                };
                Some((visible, line.widgets))
            })
            .unzip();
        Viewport {
            lines: visible,
            widgets,
            scroll: ScrollPosition { row, y },
            measured: self.measured,
            cell_widths: self.column_widths.measured,
        }
    }
}

fn shift(lines: &mut VecDeque<(usize, Pixels)>, by: Pixels) {
    for (_, y) in lines {
        *y += by;
    }
}

/// Lays out one line outside of a frame, with the widget sizes known from earlier frames.
pub(crate) fn layout_line_with_known_sizes(
    display: &Display,
    row: usize,
    heights: &HeightMap,
    sizes: &WidgetSizes,
    text_system: &WindowTextSystem,
) -> VisibleLine {
    let span = display.line_at(row);
    let mut measure = |request: WidgetRequest| {
        let known = sizes.get(&(request.layer, request.widget.key().clone()));
        known.copied().unwrap_or_else(|| {
            let estimate = request.widget.estimate();
            match request.slot {
                WidgetSlot::Inline => estimate,
                WidgetSlot::Block => size(request.available_width, estimate.height),
            }
        })
    };
    let table_row = display.table_row(span.rows.start);
    let widths = table_row
        .as_ref()
        .map(|row| display.column_widths(row, heights, sizes, text_system, &mut Vec::new()));
    let table = table_row.as_ref().zip(widths.as_ref());
    let table = table.map(|(row, widths)| TableLine { row, widths });
    let layout = layout_line(display, &span, table.as_ref(), text_system, &mut measure);
    VisibleLine {
        span,
        y: Pixels::ZERO,
        layout: Arc::new(layout),
    }
}

impl VisibleLine {
    /// The place of the line in the text, counted from one.
    pub fn number(&self) -> usize {
        self.span.rows.start + 1
    }

    /// The caret position nearest to a point, relative to the text column and the line's top.
    pub fn offset_at(&self, x: Pixels, y: Pixels) -> (usize, crate::Bias) {
        let (offset, affinity) = self.layout.offset_at(point(x, y));
        (self.span.range.start + offset, affinity)
    }
}
