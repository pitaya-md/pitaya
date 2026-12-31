use crate::{
    actions::{self, KEY_CONTEXT, READING_KEY_CONTEXT, SINGLE_LINE_KEY_CONTEXT},
    brackets::matching_brackets,
    change::Bias,
    folding::place_fold_controls,
    history::EditKind,
    hover::Pointed,
    line_layout::{Fragment, LineLayout, Row, RunStyle, TextBox},
    line_numbers::{LineNumbers, PlacedNumber},
    modal::CaretShape,
    motion::Motion,
    selection::Selections,
    view::Editor,
    viewport::{ScrollRequest, Viewport, VisibleLine},
};
use gpui::{
    AnyElement, App, AvailableSpace, BorderStyle, Bounds, ContentMask, Context, CursorStyle,
    DispatchPhase, Div, Edges, Element, ElementId, ElementInputHandler, Entity, Focusable,
    GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, LayoutId, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, Point, RenderOnce, ScrollEvent, Stateful, Style, Styled,
    Subscription, Window, div, fill, outline, point, px, relative, size,
};
use smallvec::SmallVec;
use std::{ops::Range, sync::Arc};

/// The text shows through the caret that covers it.
const BLOCK_CARET_OPACITY: f32 = 0.45;
const EMPTY_CELL_OPACITY: f32 = 0.06;

/// Lays out and paints the visible lines of an [`Editor`].
pub(crate) struct EditorElement {
    editor: Entity<Editor>,
}

pub(crate) struct PrepaintState {
    hitbox: Hitbox,
    viewport: Viewport,
    /// The top left corner of the text column.
    origin: Point<Pixels>,
    selections: Selections,
    matches: Arc<[Range<usize>]>,
    /// The brackets that belong together at the carets.
    brackets: Vec<Range<usize>>,
    /// The part of the editor that shows text.
    text_area: Bounds<Pixels>,
    numbers: Vec<PlacedNumber>,
    fold_controls: Vec<AnyElement>,
    /// What a screen reader gets. Nothing of it can be seen.
    accessible: Vec<AnyElement>,
}

impl EditorElement {
    pub fn new(editor: Entity<Editor>) -> Self {
        Self { editor }
    }
}

/// Decides once the window can be asked for the focus.
#[derive(IntoElement)]
struct EditorRoot {
    editor: Entity<Editor>,
    element: EditorElement,
}

/// Gives the editor the focus back when the part of a widget that has it is not drawn any more.
struct FocusReturn {
    _focus_lost: Subscription,
}

impl RenderOnce for EditorRoot {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self { editor, element } = self;
        let focus_handle = editor.focus_handle(cx);
        let key = ("editor-focus-return", editor.entity_id());
        window.use_keyed_state(key, cx, |window, cx| FocusReturn {
            _focus_lost: cx.on_focus_lost(window, move |_, window, cx| {
                if window.focus_lost_restore_target(cx).as_ref() == Some(&focus_handle) {
                    window.focus(&focus_handle, cx);
                }
            }),
        });
        editor.update(cx, |editor, cx| editor.root(element, window, cx))
    }
}

impl Element for EditorElement {
    type RequestLayoutState = ();
    type PrepaintState = PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Some(("editor", self.editor.entity_id()).into())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            size: size(relative(1.).into(), relative(1.).into()),
            ..Style::default()
        };
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> PrepaintState {
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let input = self
            .editor
            .update(cx, |editor, cx| editor.begin_frame(bounds, window, cx));
        let selections = input.selections.clone();
        let column_left = input.column_left;
        let has_numbers = input.display.style.line_numbers.is_some();
        let sideways_width = if input.display.is_single_line {
            input.display.wrap_width
        } else {
            bounds.size.width - column_left - input.display.style.padding.right
        };
        let shown = match input.request {
            Some(ScrollRequest::Show(offset)) => Some(offset),
            _ => None,
        };
        let mut viewport = Viewport::new(input, window, cx);
        let scrolled = self.editor.update(cx, |editor, _| {
            editor.place_sideways(&viewport, shown, sideways_width)
        });
        let origin =
            window.pixel_snap_point(point(bounds.left() + column_left + scrolled, bounds.top()));
        let mut text_area = bounds;
        if has_numbers && scrolled != Pixels::ZERO {
            text_area.origin.x += column_left;
            text_area.size.width -= column_left;
        }
        let numbers = LineNumbers::new(self.editor.read(cx), window)
            .map(|numbers| numbers.place(&viewport.lines, bounds.origin, column_left, window));
        let corner = bounds.origin;
        let fold_controls = window.with_content_mask(Some(ContentMask { bounds }), |window| {
            place_fold_controls(
                &self.editor,
                &viewport.lines,
                corner,
                column_left,
                window,
                cx,
            )
        });
        let passages = self.editor.update(cx, |editor, cx| {
            editor.accessible_passages(&viewport.lines, origin, window, cx)
        });
        let told = self.editor.read(cx).told.clone();
        let mut passage_id = 0;
        let mut accessible = Vec::with_capacity(passages.len());
        window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
            let mut lines = viewport.lines.iter().zip(&mut viewport.widgets);
            let mut place = |count, window: &mut Window, cx: &mut App| {
                for (line, widgets) in lines.by_ref().take(count) {
                    for (placed, widget) in line.layout.widgets.iter().zip(widgets) {
                        let origin = origin + point(px(0.), line.y) + placed.bounds.origin;
                        widget.update(window, |element, window| {
                            element.prepaint_at(origin, window, cx);
                        });
                    }
                }
            };
            // A reader gets widgets and text in the order in which they are here.
            let mut placed = 0;
            for passage in passages {
                let count = passage.lines_with_widgets.saturating_sub(placed);
                place(count, window, cx);
                placed += count;
                let mut element = passage.into_element(&mut passage_id, &self.editor, &told);
                let space = AvailableSpace::min_size();
                element.prepaint_as_root(origin, space, window, cx);
                accessible.push(element);
            }
            place(usize::MAX, window, cx);
        });
        self.editor.update(cx, |editor, cx| {
            editor.finish_frame(bounds, origin, &viewport, cx);
        });
        let brackets = self.brackets(&selections, &viewport.lines, window, cx);
        PrepaintState {
            hitbox,
            viewport,
            origin,
            selections,
            matches: self.editor.read(cx).matches().clone(),
            brackets,
            text_area,
            numbers: numbers.unwrap_or_default(),
            fold_controls,
            accessible,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        state: &mut PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let editor = self.editor.read(cx);
        let focus_handle = editor.focus_handle.clone();
        let style = editor.display.style.clone();
        let (caret_shape, snapshot) = (editor.caret_shape, editor.display.text.clone());
        let cursor = if let Some(cursor) = editor.table_cursor() {
            cursor
        } else if editor.points_at_link {
            CursorStyle::PointingHand
        } else {
            CursorStyle::IBeam
        };
        let shows_carets =
            !editor.is_reading && focus_handle.is_focused(window) && editor.blink.is_visible();
        window.handle_input(
            &focus_handle,
            ElementInputHandler::new(bounds, self.editor.clone()),
            cx,
        );
        window.set_cursor_style(cursor, &state.hitbox);
        let is_pointed = state.hitbox.is_hovered(window);
        let pointed = is_pointed
            .then(|| Pointed::at(window.mouse_position(), state.origin, &state.viewport.lines))
            .flatten();
        self.register_mouse_listeners(&state.hitbox, pointed.clone(), window);

        let caret_line = style
            .caret_line
            .filter(|_| !editor.is_reading && !editor.is_single_line());
        let box_width = (!editor.display.wraps()).then_some(editor.extent.end);
        let wrap_width = editor.display.wrap_width;
        let column_width = box_width.map_or(wrap_width, |width| width.max(wrap_width));
        window.paint_quad(fill(bounds, style.background));
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for number in &state.numbers {
                number.paint(window, cx);
            }
            for control in &mut state.fold_controls {
                control.paint(window, cx);
            }
        });
        let text_area = state.text_area;
        window.with_content_mask(Some(ContentMask { bounds: text_area }), |window| {
            for line in state.viewport.lines.iter() {
                if let Some(color) = caret_line.filter(|_| has_caret(line, &state.selections)) {
                    let text = line.layout.text_box;
                    let top = line.y + text.top();
                    let left = state.origin + point(-style.padding.left, top);
                    let width = column_width + style.padding.left + style.padding.right;
                    let area = Bounds::new(left, size(width, text.size.height));
                    window.paint_quad(fill(area, color));
                }
            }
            let empty_cell = style.text.color.opacity(EMPTY_CELL_OPACITY);
            for area in self.editor.read(cx).empty_cells(&state.viewport.lines) {
                let area = fill(area + state.origin, empty_cell);
                window.paint_quad(area.corner_radii(px(4.)));
            }
            for line in &state.viewport.lines {
                let origin = state.origin + point(px(0.), line.y);
                paint_line_box(&line.layout, origin, box_width, window);
                let pointed_row = pointed.as_ref().filter(|pointed| pointed.is_on_row(line));
                let background = pointed_row
                    .and(line.layout.row_hover)
                    .or(line.layout.row_background);
                let mark = pointed.as_ref().and_then(|pointed| pointed.mark_on(line));
                let row = [background, line.layout.separator];
                for (area, color) in row.into_iter().flatten() {
                    window.paint_quad(fill(area + origin, color));
                }
                paint_text_backgrounds(&line.layout, origin, mark, window);
                let matches = matches_in(&state.matches, &line.span.range);
                for found in matches {
                    let is_selected = is_selected(&state.selections, found);
                    let color = if is_selected {
                        style.selected_search_match
                    } else {
                        style.search_match
                    };
                    for area in selected_bounds(line, found.clone()) {
                        window.paint_quad(fill(area + state.origin, color).corner_radii(px(2.)));
                    }
                }
                for bracket in &state.brackets {
                    if !selected_bounds(line, bracket.clone()).is_empty() {
                        let area = block_caret(line, bracket.start, bracket.end);
                        window.paint_quad(fill(area + state.origin, style.matching_bracket));
                    }
                }
                for selection in state.selections.iter() {
                    let range = selection.range();
                    if matches
                        .binary_search_by_key(&range.start, |found| found.start)
                        .is_ok_and(|index| matches[index] == range)
                    {
                        continue;
                    }
                    for area in self.selected_areas(line, range, cx) {
                        window.paint_quad(fill(area + state.origin, style.selection));
                    }
                }
            }
            window.paint_layer(|window| {
                for line in &state.viewport.lines {
                    let origin = state.origin + point(px(0.), line.y);
                    let mark = pointed.as_ref().and_then(|pointed| pointed.mark_on(line));
                    paint_glyphs(&line.layout, origin, mark, window);
                    paint_underlines(&line.layout, origin, mark, window);
                }
            });
            for line in &state.viewport.lines {
                let origin = state.origin + point(px(0.), line.y);
                paint_strikethroughs(&line.layout, origin, window);
            }
            for widget in state.viewport.widgets.iter_mut().flatten() {
                widget.update(window, |element, window| element.paint(window, cx));
            }
            for element in &mut state.accessible {
                element.paint(window, cx);
            }
            if shows_carets {
                for selection in state.selections.iter() {
                    let block = (caret_shape == CaretShape::Block).then(|| {
                        let is_forward = selection.anchor < selection.head;
                        if is_forward {
                            snapshot.previous_grapheme(selection.head)
                        } else {
                            selection.head
                        }
                    });
                    let offset = block.unwrap_or(selection.head);
                    let line = state.viewport.lines.iter().find(|line| {
                        let range = &line.span.range;
                        range.start <= offset && offset <= range.end
                    });
                    if let (Some(line), Some(offset)) = (line, block) {
                        let area = block_caret(line, offset, snapshot.next_grapheme(offset));
                        let color = style.caret.opacity(BLOCK_CARET_OPACITY);
                        window.paint_quad(fill(area + state.origin, color));
                    } else if let Some(line) = line {
                        let caret = line
                            .layout
                            .caret(selection.head - line.span.range.start, selection.affinity);
                        let origin = window
                            .pixel_snap_point(state.origin + point(caret.x, line.y + caret.top));
                        let caret = Bounds::new(origin, size(style.caret_width, caret.height));
                        window.paint_quad(fill(caret, style.caret));
                    }
                }
            }
        });
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.editor.read(cx).paint_table_tools(window);
        });
    }
}

/// The box on the character from `offset` to `next`. A line's end gets one of half the height.
fn block_caret(line: &VisibleLine, offset: usize, next: usize) -> Bounds<Pixels> {
    let start = line.span.range.start;
    let caret = line.layout.caret(offset - start, Bias::Right);
    let end = (next <= line.span.range.end)
        .then(|| line.layout.caret(next - start, Bias::Left))
        .filter(|end| end.row == caret.row && end.x != caret.x)
        .map_or(caret.x + caret.height / 2., |end| end.x);
    Bounds::from_corners(
        point(caret.x.min(end), line.y + caret.top),
        point(caret.x.max(end), line.y + caret.top + caret.height),
    )
}

fn has_caret(line: &VisibleLine, selections: &Selections) -> bool {
    let range = &line.span.range;
    selections
        .iter()
        .any(|selection| range.start <= selection.head && selection.head <= range.end)
}

impl EditorElement {
    fn brackets(
        &self,
        selections: &Selections,
        lines: &[VisibleLine],
        window: &Window,
        cx: &App,
    ) -> Vec<Range<usize>> {
        let editor = self.editor.read(cx);
        let is_marked = !editor.is_reading
            && editor.display.style.matching_bracket.a > 0.
            && editor.focus_handle.is_focused(window);
        let shown = lines.first().zip(lines.last()).filter(|_| is_marked);
        shown.map_or_else(Vec::new, |(first, last)| {
            let shown = first.span.range.start..last.span.range.end;
            matching_brackets(&editor.display.text, selections, &shown)
        })
    }

    fn selected_areas(
        &self,
        line: &VisibleLine,
        selected: Range<usize>,
        cx: &App,
    ) -> Vec<Bounds<Pixels>> {
        let editor = self.editor.read(cx);
        let cells = (!editor.is_reading)
            .then(|| {
                editor
                    .display
                    .selected_cells(&selected, line.span.rows.start)
            })
            .flatten();
        let Some(cells) = cells else {
            return selected_bounds(line, selected);
        };
        let start = line.span.range.start;
        let bounds = cells.iter().filter_map(|cell| {
            let cell = cell.start - start..cell.end - start;
            line.layout.table_cell_bounds(&cell)
        });
        bounds.map(|area| area + point(px(0.), line.y)).collect()
    }

    /// `pointed` is what is painted as under the pointer.
    fn register_mouse_listeners(
        &self,
        hitbox: &Hitbox,
        pointed: Option<Pointed>,
        window: &mut Window,
    ) {
        let editor = self.editor.clone();
        let area = hitbox.clone();
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble
                && event.button == MouseButton::Left
                && area.is_hovered(window)
            {
                editor.update(cx, |editor, cx| {
                    if !editor.press_table_tool(event.position, event.click_count, window, cx)
                        && !editor.press_link(event.position, &event.modifiers, cx)
                    {
                        editor.mouse_down(event, window, cx);
                    }
                });
                window.prevent_default();
                cx.stop_propagation();
            }
        });
        let editor = self.editor.clone();
        let area = hitbox.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                let is_pointed = area.is_hovered(window);
                editor.update(cx, |editor, cx| {
                    let frame = editor.frame.as_ref().filter(|_| is_pointed);
                    let now = frame.and_then(|frame| Pointed::in_frame(event.position, frame));
                    if now != pointed {
                        cx.notify();
                    }
                    editor.hover_line(event.position, cx);
                    editor.hover_table(event.position, event.dragging(), cx);
                    if event.dragging() {
                        editor.drag_to(event.position, cx);
                    } else {
                        editor.finish_drag(cx);
                    }
                    editor.point_at_links(event.position, &event.modifiers, cx);
                });
            }
        });
        let editor = self.editor.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && event.button == MouseButton::Left {
                let (edit, open) = editor.update(cx, |editor, cx| {
                    let open = editor.release_link(event.position, event.modifiers, cx);
                    editor.finish_drag(cx);
                    let edit = editor.release_table_tool(event.position, cx);
                    (edit, open)
                });
                if let Some(edit) = edit {
                    edit(cx);
                }
                if let Some(open) = open {
                    open(cx);
                }
            }
        });
        let editor = self.editor.clone();
        let area = hitbox.clone();
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && area.should_handle_scroll(window) {
                editor.update(cx, |editor, cx| {
                    let line_height = editor.style().text.line_height_in_pixels(window.rem_size());
                    let delta = event.delta.pixel_delta(line_height);
                    if editor.is_single_line() {
                        if delta.x != Pixels::ZERO {
                            editor.scroll_sideways_by(-delta.x, cx);
                            cx.stop_propagation();
                        }
                        return;
                    }
                    if !editor.display.wraps() && delta.x.abs() > delta.y.abs() {
                        editor.scroll_sideways_by(-delta.x, cx);
                    } else if editor.content_height() <= area.size.height {
                        // What is around text that fits scrolls instead.
                        return;
                    } else if delta.y != Pixels::ZERO {
                        editor.scroll_by(-delta.y, cx);
                    }
                    cx.stop_propagation();
                });
            }
        });
    }
}

/// Boxes are as wide as the column, or at least `min_width` where text does not wrap.
fn paint_line_box(
    layout: &LineLayout,
    origin: Point<Pixels>,
    min_width: Option<Pixels>,
    window: &mut Window,
) {
    let mut area = layout.text_box + origin;
    if let Some(min_width) = min_width {
        area.size.width = area.size.width.max(min_width);
    }
    for style in &layout.line_styles {
        if let Some(background) = style.background {
            window.paint_quad(fill(area, background).corner_radii(style.corner_radii));
        }
        if let Some(border) = style.border {
            let mut quad = outline(area, border.color, BorderStyle::Solid);
            quad.border_widths = border.widths;
            window.paint_quad(quad.corner_radii(style.corner_radii));
        }
        if let Some(bar) = style.leading_bar {
            let bar_area = Bounds::new(area.origin, size(bar.width, area.size.height));
            window.paint_quad(fill(bar_area, bar.color));
        }
        area = Bounds::from_corners(
            area.origin + point(style.leading_width(), style.padding.top),
            area.bottom_right() - point(style.padding.right, style.padding.bottom),
        );
    }
}

/// Calls `paint` for every stretch of a row whose characters share a style.
fn for_each_run(
    layout: &LineLayout,
    row: &Row,
    has_look: impl Fn(&RunStyle) -> bool,
    mut paint: impl FnMut(&RunStyle, Range<Pixels>),
) {
    if !layout.styles.iter().any(&has_look) {
        return;
    }
    let mut current: Option<(usize, Range<Pixels>)> = None;
    for cell in layout.row_cells(row) {
        match &mut current {
            Some((style, x)) if *style == cell.style && (x.end - cell.x.start).abs() < px(0.5) => {
                x.end = cell.x.end;
            }
            Some((style, x)) if *style == cell.style && (x.start - cell.x.end).abs() < px(0.5) => {
                x.start = cell.x.start;
            }
            _ => {
                if let Some((style, x)) = current.replace((cell.style, cell.x.clone())) {
                    paint(&layout.styles[style], x);
                }
            }
        }
    }
    if let Some((style, x)) = current {
        paint(&layout.styles[style], x);
    }
}

fn touches(a: &Bounds<Pixels>, b: &Bounds<Pixels>) -> bool {
    a.left() <= b.right() + px(0.5) && b.left() <= a.right() + px(0.5)
}

/// The rows that the window shows a part of. Marks may reach as far out of a row as it is high.
fn shown_rows<'a>(
    layout: &'a LineLayout,
    origin: Point<Pixels>,
    window: &Window,
) -> impl Iterator<Item = &'a Row> + use<'a> {
    let shown = window.content_mask().bounds;
    let (top, bottom) = (shown.top() - origin.y, shown.bottom() - origin.y);
    layout
        .rows
        .iter()
        .filter(move |row| row.top - row.height < bottom && row.top + row.height * 2. > top)
}

fn paint_text_backgrounds(
    layout: &LineLayout,
    origin: Point<Pixels>,
    pointed: Option<&Range<usize>>,
    window: &mut Window,
) {
    if !layout
        .styles
        .iter()
        .any(|style| style.background(pointed).is_some())
    {
        return;
    }
    for row in shown_rows(layout, origin, window) {
        let mut boxes = SmallVec::<[(TextBox, Bounds<Pixels>); 4]>::new();
        let mut is_open = false;
        let mut has_widget = false;
        for cell in layout.row_cells(row) {
            // A widget is in the box when text of the box comes after it.
            if cell.is_widget() {
                has_widget = true;
                continue;
            }
            let style = &layout.styles[cell.style];
            let Some(text_box) = style.background(pointed) else {
                is_open = false;
                continue;
            };
            let area = Bounds::from_corners(
                point(cell.x.start, row.top + row.baseline - style.ascent),
                point(cell.x.end, row.top + row.baseline + style.descent),
            );
            match boxes.last_mut() {
                // Text with several looks in one box, such as code with its signs.
                Some((last, bounds))
                    if is_open && *last == text_box && (has_widget || touches(bounds, &area)) =>
                {
                    *bounds = bounds.union(&area);
                }
                _ => boxes.push((text_box, area)),
            }
            is_open = true;
            has_widget = false;
        }
        for (text_box, area) in boxes {
            let area = area.extend(Edges {
                left: text_box.outset,
                right: text_box.outset,
                ..Edges::default()
            });
            let mut quad = fill(area + origin, text_box.color);
            if let Some(border) = text_box.border {
                quad = quad.border_widths(px(1.)).border_color(border);
            }
            window.paint_quad(quad.corner_radii(text_box.corner_radius));
        }
    }
}

fn paint_glyphs(
    layout: &LineLayout,
    origin: Point<Pixels>,
    pointed: Option<&Range<usize>>,
    window: &mut Window,
) {
    for row in shown_rows(layout, origin, window) {
        let baseline = origin + point(px(0.), row.top + row.baseline);
        for fragment in &layout.fragments[row.fragments.clone()] {
            paint_fragment(layout, fragment, baseline, pointed, window);
        }
    }
}

fn paint_underlines(
    layout: &LineLayout,
    origin: Point<Pixels>,
    pointed: Option<&Range<usize>>,
    window: &mut Window,
) {
    for row in shown_rows(layout, origin, window) {
        for_each_run(
            layout,
            row,
            |style| style.underline(pointed).is_some(),
            |style, x| {
                if let Some(underline) = style.underline(pointed) {
                    let y = row.top + row.baseline + style.descent * 0.6;
                    let (start, width) = (origin + point(x.start, y), x.end - x.start);
                    match underline.color {
                        // GPUI 0.3 applies the opacity of a straight underline twice on Linux.
                        Some(color) if !underline.wavy => {
                            let line = Bounds::new(start, size(width, underline.thickness));
                            window.paint_quad(fill(line, color));
                        }
                        _ => window.paint_underline(start, width, underline),
                    }
                }
            },
        );
    }
}

fn paint_strikethroughs(layout: &LineLayout, origin: Point<Pixels>, window: &mut Window) {
    for row in shown_rows(layout, origin, window) {
        for_each_run(
            layout,
            row,
            |style| style.strikethrough.is_some(),
            |style, x| {
                if let Some(strikethrough) = &style.strikethrough {
                    let y = row.top + row.baseline - style.ascent * 0.3;
                    window.paint_strikethrough(
                        origin + point(x.start, y),
                        x.end - x.start,
                        strikethrough,
                    );
                }
            },
        );
    }
}

fn paint_fragment(
    layout: &LineLayout,
    fragment: &Fragment,
    baseline: Point<Pixels>,
    pointed: Option<&Range<usize>>,
    window: &mut Window,
) {
    let piece = &layout.pieces[fragment.piece];
    let origin = baseline + point(fragment.offset, px(0.));
    let mut style = 0;
    for run in &piece.layout.runs {
        for glyph in run.glyphs.iter() {
            if !fragment.text.contains(&glyph.index) {
                continue;
            }
            let starts_later = |style: usize| piece.styles[style].0 > glyph.index;
            let ended = |style: usize| {
                piece
                    .styles
                    .get(style + 1)
                    .is_some_and(|(start, _)| *start <= glyph.index)
            };
            if starts_later(style) || ended(style) {
                style = piece
                    .styles
                    .partition_point(|(start, _)| *start <= glyph.index)
                    - 1;
            }
            let run_style = &layout.styles[piece.styles[style].1];
            let position = origin + glyph.position - point(px(0.), run_style.rise);
            let font_size = piece.layout.font_size;
            let painted = if glyph.is_emoji {
                window.paint_emoji(position, run.font_id, glyph.id, font_size)
            } else {
                window.paint_glyph(
                    position,
                    run.font_id,
                    glyph.id,
                    font_size,
                    run_style.color(pointed),
                )
            };
            if let Err(error) = painted {
                log::error!("cannot paint a glyph: {error}");
            }
        }
    }
}

/// The matches that a line shows a part of.
fn matches_in<'a>(matches: &'a [Range<usize>], line: &Range<usize>) -> &'a [Range<usize>] {
    let start = matches.partition_point(|found| found.end <= line.start);
    let matches = &matches[start..];
    &matches[..matches.partition_point(|found| found.start < line.end)]
}

fn is_selected(selections: &Selections, found: &Range<usize>) -> bool {
    selections
        .iter()
        .any(|selection| selection.range() == *found)
}

/// The areas of a line that a selected range covers, relative to the text column and the top of
/// the editor.
fn selected_bounds(line: &VisibleLine, selected: Range<usize>) -> Vec<Bounds<Pixels>> {
    let range = &line.span.range;
    if selected.is_empty() || selected.end < range.start || selected.start > range.end {
        return Vec::new();
    }
    let relative =
        selected.start.saturating_sub(range.start)..selected.end.saturating_sub(range.start);
    let offset = point(px(0.), line.y);
    let starts_before = selected.start < range.start;
    let bounds = line.layout.selection_bounds(relative, starts_before);
    bounds.into_iter().map(|bounds| bounds + offset).collect()
}

impl Editor {
    /// The areas in the window that a range of visible text covers.
    pub fn selected_bounds(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        let Some(frame) = &self.frame else {
            return Vec::new();
        };
        frame
            .lines
            .iter()
            .flat_map(|line| selected_bounds(line, range.clone()))
            .map(|bounds| bounds + frame.origin)
            .collect()
    }

    pub(crate) fn with_actions(
        &self,
        element: EditorElement,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        EditorRoot {
            editor: cx.entity(),
            element,
        }
    }

    /// The keys and actions are those of the element with the focus: the editor, or something in
    /// one of its widgets.
    fn root(
        &self,
        element: EditorElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // What holds a field shares this handle. A tab stop out there too would hold `shift-tab`.
        let focus = self.focus_handle.clone().tab_stop(self.is_single_line());
        let root = div()
            .size_full()
            .track_focus(&focus)
            .on_modifiers_changed(cx.listener(
                |editor, event: &ModifiersChangedEvent, window, cx| {
                    editor.point_at_links(window.mouse_position(), &event.modifiers, cx);
                    cx.notify();
                },
            ));
        let is_in_widget =
            self.focus_handle.contains_focused(window, cx) && !self.focus_handle.is_focused(window);
        let root = if is_in_widget {
            root.on_key_down(cx.listener(|editor, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                    window.focus(&editor.focus_handle, cx);
                    cx.stop_propagation();
                }
            }))
        } else {
            self.with_own_actions(root, cx)
        };
        self.readable(root.id("text"), cx).child(element)
    }

    fn with_own_actions(&self, root: Div, cx: &mut Context<Self>) -> Div {
        let mut root = root.key_context(if self.is_single_line() {
            SINGLE_LINE_KEY_CONTEXT
        } else if self.is_reading {
            READING_KEY_CONTEXT
        } else {
            KEY_CONTEXT
        });
        root = self.with_added_actions(root);
        macro_rules! motions {
            ($($motion:ident => $move:ident, $select:ident;)*) => {$(
                root = root
                    .on_action(cx.listener(|editor, _: &actions::$move, window, cx| {
                        editor.move_selections(Motion::$motion, false, window, cx);
                    }))
                    .on_action(cx.listener(|editor, _: &actions::$select, window, cx| {
                        editor.move_selections(Motion::$motion, true, window, cx);
                    }));
            )*};
        }
        macro_rules! deletions {
            ($($delete:ident => $motion:ident;)*) => {$(
                root = root.on_action(cx.listener(|editor, _: &actions::$delete, window, cx| {
                    editor.delete(Motion::$motion, window, cx);
                }));
            )*};
        }
        motions! {
            Left => MoveLeft, SelectLeft;
            Right => MoveRight, SelectRight;
            Up => MoveUp, SelectUp;
            Down => MoveDown, SelectDown;
            WordLeft => MoveWordLeft, SelectWordLeft;
            WordRight => MoveWordRight, SelectWordRight;
            RowLeft => MoveToRowLeft, SelectToRowLeft;
            RowRight => MoveToRowRight, SelectToRowRight;
            RowStart => MoveToRowStart, SelectToRowStart;
            RowEnd => MoveToRowEnd, SelectToRowEnd;
            DocumentStart => MoveToDocumentStart, SelectToDocumentStart;
            DocumentEnd => MoveToDocumentEnd, SelectToDocumentEnd;
            PageUp => MovePageUp, SelectPageUp;
            PageDown => MovePageDown, SelectPageDown;
        }
        deletions! {
            Backspace => Left;
            Delete => Right;
            DeleteToPreviousWordStart => PreviousWordStart;
            DeleteToNextWordEnd => NextWordEnd;
            DeleteToRowStart => RowStart;
            DeleteToRowEnd => RowEnd;
        }
        if !self.is_single_line() {
            root = root
                .on_action(
                    cx.listener(|editor, _: &actions::AddCaretAbove, window, cx| {
                        editor.add_caret(Motion::Up, window, cx);
                    }),
                )
                .on_action(
                    cx.listener(|editor, _: &actions::AddCaretBelow, window, cx| {
                        editor.add_caret(Motion::Down, window, cx);
                    }),
                )
                .on_action(
                    cx.listener(|editor, _: &actions::KeepPrimarySelection, _, cx| {
                        editor.keep_primary_selection(cx);
                    }),
                )
                .on_action(cx.listener(|editor, _: &actions::InsertNewline, _, cx| {
                    editor.insert("\n", EditKind::Typing, cx);
                }))
                .on_action(cx.listener(|editor, _: &actions::InsertTab, _, cx| {
                    editor.insert("\t", EditKind::Typing, cx);
                }))
                .on_action(cx.listener(|editor, _: &actions::CopyLine, _, cx| {
                    editor.copy_lines(cx);
                }))
                .on_action(cx.listener(|editor, _: &actions::DuplicateLine, _, cx| {
                    editor.duplicate_lines(cx);
                }));
        }
        root.on_action(cx.listener(|editor, _: &actions::SelectAll, _, cx| editor.select_all(cx)))
            .on_action(cx.listener(|editor, _: &actions::Undo, _, cx| editor.undo(cx)))
            .on_action(cx.listener(|editor, _: &actions::Redo, _, cx| editor.redo(cx)))
            .on_action(cx.listener(|editor, _: &actions::Cut, _, cx| editor.cut(cx)))
            .on_action(cx.listener(|editor, _: &actions::Copy, _, cx| editor.copy(cx)))
            .on_action(cx.listener(|editor, _: &actions::Paste, _, cx| {
                if let Some(item) = cx.read_from_clipboard() {
                    editor.paste_item(&item, cx);
                }
            }))
            .on_action(cx.listener(|editor, _: &actions::PasteAsPlainText, _, cx| {
                if let Some(item) = cx.read_from_clipboard() {
                    editor.paste_plain(&item, cx);
                }
            }))
            .on_action(
                cx.listener(|_, _: &actions::ShowCharacterPalette, window, _| {
                    window.show_character_palette();
                }),
            )
    }
}
