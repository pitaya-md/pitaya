use crate::table_tools::TableTools;
use crate::{
    accessible::Told,
    blink::Blink,
    buffer::{Buffer, BufferEvent},
    decoration::DecorationSet,
    display::{Display, Layer, LayerId, WidgetSizes},
    element::EditorElement,
    folding::{FOLDS, Folding},
    height_map::{HeightMap, RowHeight},
    line_numbers::LineNumbers,
    link::Links,
    modal::{CaretShape, ReadTyping},
    mouse::Drag,
    pairs::PairsAt,
    style::EditorStyle,
    table::{Edits, FitCell},
    viewport::{ScrollPosition, ScrollRequest, Viewport, ViewportInput, VisibleLine},
};
use gpui::{
    Action, App, Bounds, Context, Div, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, Pixels, Point, Render, SharedString, Subscription, Window, px,
};
use rustc_hash::FxHashSet;
use smallvec::SmallVec;
use std::{borrow::Cow, ops::Range, rc::Rc, sync::Arc};
use text::{
    Bias, ChangeSet, Closers, EditError, EditKind, LineEnding, Selection, Selections, Snapshot,
    moved_matches,
};

/// Rows closer than this are re-estimated in one pass.
const ESTIMATE_GAP: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorEvent {
    /// The user or the program moved a selection, or an edit did.
    SelectionsChanged,
    /// The lines on the screen changed. The range covers them.
    ViewportChanged(Range<usize>),
    Focused,
    Blurred,
}

/// Shows and edits a [`Buffer`].
///
/// The editor follows its buffer through every change, whoever makes it. What it draws besides
/// plain text comes from the decoration layers that callers set.
pub struct Editor {
    buffer: Entity<Buffer>,
    pub(crate) display: Display,
    pub(crate) selections: Selections,
    heights: HeightMap,
    widget_sizes: WidgetSizes,
    pub(crate) fit_cell: Option<FitCell>,
    pub(crate) table_tools: TableTools,
    /// `None` until the first frame after the style or the width changed.
    average_char_width: Option<Pixels>,
    scroll: ScrollPosition,
    scroll_request: Option<ScrollRequest>,
    /// How much of the top something covers.
    covered_top: Pixels,
    centers_caret: bool,
    pub(crate) frame: Option<Frame>,
    pub(crate) focus_handle: FocusHandle,
    pub(crate) blink: Blink,
    pub(crate) drag: Option<Drag>,
    /// What callers added with [`Editor::on_action`].
    actions: Vec<AddAction>,
    pub(crate) links: Option<Rc<Links>>,
    pub(crate) is_link_pressed: bool,
    /// Whether a click where the pointer is would open a link.
    pub(crate) points_at_link: bool,
    /// How far text that does not wrap is scrolled to the left.
    scroll_left: Pixels,
    /// How far the lines reach that were drawn since the style or the width changed, relative to the
    /// column. Only for text that does not wrap.
    pub(crate) extent: Range<Pixels>,
    pub(crate) folding: Option<Rc<Folding>>,
    /// The row of the line under the pointer.
    pub(crate) hovered_row: Option<usize>,
    /// What a search found, in order.
    matches: Arc<[Range<usize>]>,
    /// Whether the next focus leaves the selection as it is, because the window's deactivation took
    /// the focus or because the app chose a selection since.
    keeps_selection: bool,
    read_only: bool,
    pub(crate) is_reading: bool,
    pub(crate) read_typing: Option<ReadTyping>,
    pub(crate) caret_shape: CaretShape,
    pub(crate) pairs: Option<PairsAt>,
    /// The offsets of characters that the editor added to close a pair.
    pub(crate) closers: Closers,
    /// What was selected at each caret when an input method started to compose.
    pub(crate) composed_over: Vec<Arc<str>>,
    pub(crate) name: Option<SharedString>,
    pub(crate) told: Told,
    next_id: usize,
    _subscriptions: [Subscription; 3],
}

/// What was drawn last, for hit testing.
pub(crate) struct Frame {
    pub bounds: Bounds<Pixels>,
    /// The top left corner of the text column.
    pub origin: Point<Pixels>,
    pub lines: Vec<VisibleLine>,
}

/// Adds the listener of an action to the element that has the focus.
type AddAction = Box<dyn Fn(Div) -> Div>;

impl EventEmitter<EditorEvent> for Editor {}

impl Focusable for Editor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.with_actions(EditorElement::new(cx.entity()), cx)
    }
}

impl Editor {
    pub fn new(
        buffer: Entity<Buffer>,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_lines(false, buffer, style, window, cx)
    }

    /// An editor for one line, as in a text field. It scrolls sideways instead of wrapping, turns
    /// line breaks in what it is given into spaces, has one caret, and selects its text when the
    /// focus reaches it, unless that is by a click or after [`set_selections`](Self::set_selections). `enter`, `tab` and `escape` are left to what is
    /// around it.
    pub fn single_line(
        buffer: Entity<Buffer>,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::with_lines(true, buffer, style, window, cx)
    }

    fn with_lines(
        is_single_line: bool,
        buffer: Entity<Buffer>,
        style: EditorStyle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text = buffer.read(cx).snapshot();
        let focus_handle = cx.focus_handle();
        let subscriptions = [
            cx.subscribe(&buffer, |editor, _, BufferEvent::Edited(_), cx| {
                editor.sync(cx);
            }),
            cx.on_focus(&focus_handle, window, |editor, _, cx| {
                editor.blink.restart(cx);
                let keeps_selection = std::mem::take(&mut editor.keeps_selection);
                if editor.is_single_line() && editor.drag.is_none() && !keeps_selection {
                    editor.select_all(cx);
                }
                cx.emit(EditorEvent::Focused);
                cx.notify();
            }),
            cx.on_blur(&focus_handle, window, |editor, window, cx| {
                editor.blink.stop();
                editor.keeps_selection = !window.is_window_active();
                if editor.is_single_line() {
                    editor.scroll_left = Pixels::ZERO;
                }
                editor.finish_composition(cx);
                cx.emit(EditorEvent::Blurred);
                cx.notify();
            }),
        ];
        let folds = Layer {
            id: FOLDS,
            priority: i32::MAX,
            decorations: DecorationSet::empty(&text),
        };
        Self {
            buffer,
            display: Display {
                layers: SmallVec::from_iter([folds]),
                text,
                start: 0,
                revealing: Some(Selections::default()),
                compositions: SmallVec::new(),
                style: Arc::new(style),
                wrap_width: Pixels::ZERO,
                column_sizes: Vec::new(),
                is_single_line,
                is_source: false,
                rem_size: window.rem_size(),
            },
            selections: Selections::default(),
            heights: HeightMap::new([]),
            widget_sizes: WidgetSizes::default(),
            fit_cell: None,
            table_tools: TableTools::default(),
            average_char_width: None,
            scroll: ScrollPosition {
                row: 0,
                y: Pixels::ZERO,
            },
            scroll_request: Some(ScrollRequest::To(Pixels::ZERO)),
            covered_top: Pixels::ZERO,
            centers_caret: false,
            frame: None,
            focus_handle,
            blink: Blink::default(),
            drag: None,
            actions: Vec::new(),
            links: None,
            is_link_pressed: false,
            points_at_link: false,
            scroll_left: Pixels::ZERO,
            extent: Pixels::ZERO..Pixels::ZERO,
            folding: None,
            hovered_row: None,
            matches: Arc::default(),
            keeps_selection: false,
            read_only: false,
            is_reading: false,
            read_typing: None,
            caret_shape: CaretShape::default(),
            pairs: None,
            closers: Closers::default(),
            composed_over: Vec::new(),
            name: None,
            told: Told::default(),
            next_id: 1,
            _subscriptions: subscriptions,
        }
    }

    pub fn buffer(&self) -> &Entity<Buffer> {
        &self.buffer
    }

    /// The text the editor's selections and decorations refer to.
    pub fn snapshot(&self) -> &Snapshot {
        &self.display.text
    }

    pub fn style(&self) -> &EditorStyle {
        &self.display.style
    }

    pub fn set_style(&mut self, style: EditorStyle, cx: &mut Context<Self>) {
        self.display.style = Arc::new(style);
        self.average_char_width = None;
        cx.notify();
    }

    pub fn is_source(&self) -> bool {
        self.display.is_source
    }

    /// Shows the text as it is written, or with everything that decorations draw. As it is
    /// written, marks and the text styles of lines stay, and folds do too. Widgets, boxes around
    /// lines and the replacement of text are left out.
    pub fn set_source(&mut self, is_source: bool, cx: &mut Context<Self>) {
        if self.display.is_source != is_source {
            self.display.is_source = is_source;
            self.average_char_width = None;
            cx.notify();
        }
    }

    pub(crate) fn is_single_line(&self) -> bool {
        self.display.is_single_line
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    pub fn set_read_only(&mut self, read_only: bool) {
        self.read_only = read_only;
    }

    /// Listens for an action while the editor has the focus, before the editor itself does. A
    /// listener that leaves the action to the editor calls [`App::propagate`].
    pub fn on_action<A: Action>(
        &mut self,
        listener: impl Fn(&A, &mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let listener = Rc::new(listener);
        self.actions.push(Box::new(move |root| {
            let listener = listener.clone();
            root.on_action(move |action: &A, window, cx| listener(action, window, cx))
        }));
        cx.notify();
    }

    pub(crate) fn with_added_actions(&self, root: Div) -> Div {
        self.actions.iter().fold(root, |root, add| add(root))
    }

    /// Whether an input method has text that is not final yet.
    pub fn is_composing(&self) -> bool {
        !self.display.compositions.is_empty()
    }

    /// Whether the mouse button is down and the pointer selects text.
    pub fn is_selecting_with_pointer(&self) -> bool {
        self.drag.is_some()
    }

    /// Where the editor was drawn last in the window.
    pub fn bounds(&self) -> Option<Bounds<Pixels>> {
        self.frame.as_ref().map(|frame| frame.bounds)
    }

    pub(crate) fn next_id(&mut self) -> usize {
        self.next_id += 1;
        self.next_id - 1
    }

    /// Catches up with the buffer: moves selections, decorations and heights along with the text.
    pub(crate) fn sync(&mut self, cx: &mut Context<Self>) {
        let buffer = self.buffer.read(cx);
        if buffer.is_current(self.display.text.version()) {
            return;
        }
        let changes = buffer.changes_since(&self.display.text);
        let text = buffer.snapshot();
        let before = std::mem::replace(&mut self.display.text, text.clone());
        for layer in &mut self.display.layers {
            layer.decorations = layer.decorations.map(&changes, &text);
        }
        if !self.matches.is_empty() {
            self.matches = moved_matches(&self.matches, &changes);
        }
        self.closers.follow(&changes);
        if let Some(ScrollRequest::Show(offset)) = &mut self.scroll_request {
            *offset = changes.map_offset(*offset, Bias::Right);
        }
        self.display.start =
            text.line_start_before(changes.map_offset(self.display.start, Bias::Left));
        let revealing = self.display.revealing.as_ref();
        self.display.revealing = revealing.map(|selections| selections.map(&changes));
        for composition in &mut self.display.compositions {
            *composition = changes.map_offset(composition.start, Bias::Left)
                ..changes.map_offset(composition.end, Bias::Right);
        }
        self.follow_tables(&changes);
        if let Some(drag) = &mut self.drag {
            drag.map(&changes);
        }
        let selections = self.selections.map(&changes);
        if before.line_count() > self.scroll.row {
            let top = changes.map_offset(before.line_start(self.scroll.row), Bias::Left);
            self.scroll.row = text.row_at(top);
        }
        self.sync_heights(&before, &changes);
        self.set_selections_without_scrolling(selections, cx);
        cx.notify();
    }

    fn sync_heights(&mut self, before: &Snapshot, changes: &ChangeSet) {
        let Some(char_width) = self.average_char_width else {
            return;
        };
        let text = &self.display.text;
        let mut hunks: Vec<(Range<usize>, Range<usize>)> = Vec::new();
        for (edit, new) in changes.edits().iter().zip(changes.new_ranges()) {
            let old_rows = before.row_at(edit.range.start)..before.row_at(edit.range.end) + 1;
            let new_rows = text.row_at(new.start)..text.row_at(new.end) + 1;
            match hunks.last_mut() {
                Some((old, new)) if old_rows.start < old.end => {
                    old.end = old_rows.end;
                    new.end = new_rows.end;
                }
                _ => hunks.push((old_rows, new_rows)),
            }
        }
        for (old_rows, new_rows) in hunks.into_iter().rev() {
            let heights = self
                .display
                .estimate_heights(new_rows, char_width, &self.widget_sizes);
            self.heights.splice(old_rows, heights);
        }
    }

    /// Estimates again the heights of the rows that `ranges` touch.
    pub(crate) fn invalidate_heights(&mut self, ranges: impl IntoIterator<Item = Range<usize>>) {
        let Some(char_width) = self.average_char_width else {
            return;
        };
        let text = &self.display.text;
        let mut rows = ranges
            .into_iter()
            .map(|range| text.row_at(range.start)..text.row_at(range.end) + 1)
            .collect::<Vec<_>>();
        rows.sort_unstable_by_key(|rows| rows.start);
        for group in rows.chunk_by(|a, b| b.start < a.end + ESTIMATE_GAP) {
            let end = group.iter().map(|rows| rows.end).max().unwrap_or_default();
            let span = group[0].start..end;
            let mut heights = self
                .display
                .estimate_heights(span.clone(), char_width, &self.widget_sizes)
                .into_iter()
                .map(RowHeight::from)
                .collect::<Vec<_>>();
            let mut unchanged = span.start;
            for rows in group {
                for row in unchanged..rows.start {
                    if let Some(height) = self.heights.row(row) {
                        heights[row - span.start] = height.clone();
                    }
                }
                unchanged = unchanged.max(rows.end);
            }
            self.heights.splice(span, heights);
        }
    }

    /// Where the text that can be seen and edited starts.
    pub fn text_start(&self) -> usize {
        self.display.start
    }

    /// Leaves out the lines before the one with `offset`, as if the document started there. Follows
    /// the text through edits.
    pub fn set_text_start(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.sync(cx);
        let text = &self.display.text;
        let start = text.line_start_before(text.clip_offset(offset, Bias::Left));
        let before = std::mem::replace(&mut self.display.start, start);
        if before == start {
            return;
        }
        self.scroll.row = self.scroll.row.max(self.display.first_row());
        self.invalidate_heights(std::iter::once(before.min(start)..before.max(start)));
        self.set_selections_without_scrolling(self.selections.clone(), cx);
    }

    pub fn selections(&self) -> &Selections {
        &self.selections
    }

    /// Replaces the selections and scrolls to the primary one. Ends that are outside the text or
    /// inside a character move to the nearest valid position. An input method that is composing
    /// text has to start over.
    pub fn set_selections(&mut self, selections: impl Into<Selections>, cx: &mut Context<Self>) {
        self.keeps_selection = true;
        self.finish_composition(cx);
        self.sync(cx);
        let selections = selections.into().transform(|selection| Selection {
            anchor: self.display.text.clip_offset(selection.anchor, Bias::Left),
            head: self.display.text.clip_offset(selection.head, Bias::Left),
            ..selection
        });
        self.select_and_show(selections, cx);
    }

    fn select_and_show(&mut self, selections: Selections, cx: &mut Context<Self>) {
        self.set_selections_without_scrolling(selections, cx);
        self.scroll_request = Some(ScrollRequest::Show(self.selections.primary().head));
    }

    pub(crate) fn set_selections_without_scrolling(
        &mut self,
        selections: Selections,
        cx: &mut Context<Self>,
    ) {
        let start = self.display.start;
        let selections = if selections
            .iter()
            .any(|selection| selection.range().start < start)
        {
            selections.transform(|selection| Selection {
                anchor: selection.anchor.max(start),
                head: selection.head.max(start),
                ..selection
            })
        } else {
            selections
        };
        let selections = self.seated(selections);
        self.unfold_around(&selections);
        let changed = self.selections != selections;
        self.selections = selections;
        self.closers
            .forget_left(&self.display.text, &self.selections);
        self.update_revealed();
        if self.blink.is_running() {
            self.blink.restart(cx);
        }
        if changed {
            cx.emit(EditorEvent::SelectionsChanged);
        }
        cx.notify();
    }

    /// Marks what a search found in `text`, a snapshot of the buffer. The matches are in order. They
    /// move along with the text, and those that an edit changes are dropped.
    pub fn set_matches(
        &mut self,
        text: &Snapshot,
        matches: impl Into<Arc<[Range<usize>]>>,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let matches = matches.into();
        self.matches = if text.version() == self.display.text.version() {
            matches
        } else {
            moved_matches(&matches, &self.buffer.read(cx).changes_since(text))
        };
        self.update_revealed();
        cx.notify();
    }

    pub fn matches(&self) -> &Arc<[Range<usize>]> {
        &self.matches
    }

    /// Reveals the decorations that the selections touch. While the mouse is down nothing changes,
    /// so that the text under the pointer stays where it is.
    pub(crate) fn update_revealed(&mut self) {
        let revealing = self.is_revealing().then(|| self.selections.clone());
        if self.drag.is_some() || self.display.revealing == revealing {
            return;
        }
        let revealed = |editor: &Self| {
            let layers = editor.display.layers.iter();
            let revealing = &editor.display.revealing;
            layers
                .flat_map(|layer| {
                    let selections = revealing.iter();
                    selections.flat_map(|selections| layer.decorations.revealed(selections))
                })
                .map(|decoration| decoration.range())
                .chain(editor.display.shown_blanks())
                .collect::<Vec<_>>()
        };
        let hidden_again = revealed(self);
        self.display.revealing = revealing;
        let mut changed = revealed(self);
        if changed != hidden_again {
            changed.extend(hidden_again);
            self.invalidate_heights(changed);
        }
    }

    /// Adds an empty decoration layer. Where layers disagree, the higher priority wins, then the
    /// layer added later.
    pub fn add_decoration_layer(&mut self, priority: i32) -> LayerId {
        let id = LayerId(self.next_id());
        let index = self
            .display
            .layers
            .partition_point(|layer| layer.priority <= priority);
        self.display.layers.insert(
            index,
            Layer {
                id,
                priority,
                decorations: DecorationSet::empty(&self.display.text),
            },
        );
        id
    }

    pub fn remove_decoration_layer(&mut self, layer: LayerId, cx: &mut Context<Self>) {
        self.set_decorations(layer, DecorationSet::empty(&self.display.text), cx);
        self.display
            .layers
            .retain(|existing| existing.id != layer || existing.id == FOLDS);
    }

    /// Replaces the decorations of a layer. A set made for an older snapshot of the buffer is moved
    /// to the current text first.
    pub fn set_decorations(
        &mut self,
        layer: LayerId,
        decorations: DecorationSet,
        cx: &mut Context<Self>,
    ) {
        self.sync(cx);
        let decorations = if decorations.base().version() == self.display.text.version() {
            decorations
        } else {
            let changes = self.buffer.read(cx).changes_since(decorations.base());
            decorations.map(&changes, &self.display.text)
        };
        let Some(existing) = self
            .display
            .layers
            .iter_mut()
            .find(|existing| existing.id == layer)
        else {
            return;
        };
        let difference = existing.decorations.difference(&decorations);
        let mut removed_widgets = difference
            .removed
            .iter()
            .filter_map(|decoration| decoration.kind().widget())
            .map(|widget| (layer, widget.key().clone()))
            .collect::<FxHashSet<_>>();
        for widget in difference
            .added
            .iter()
            .filter_map(|added| added.kind().widget())
        {
            removed_widgets.remove(&(layer, widget.key().clone()));
        }
        let changed = difference
            .removed
            .iter()
            .chain(&difference.added)
            .map(|decoration| decoration.range())
            .collect::<Vec<_>>();
        existing.decorations = decorations;
        if changed.is_empty() {
            return;
        }
        for widget in &removed_widgets {
            self.widget_sizes.remove(widget);
        }
        self.invalidate_heights(changed);
        let seated = self.seated(self.selections.clone());
        if seated != self.selections {
            self.set_selections_without_scrolling(seated, cx);
        }
        cx.notify();
    }

    /// The decorations of a layer, moved along with the text since they were set.
    pub fn decorations(&self, layer: LayerId) -> Option<&DecorationSet> {
        self.display
            .layers
            .iter()
            .find(|existing| existing.id == layer)
            .map(|layer| &layer.decorations)
    }

    /// Replaces the text of ranges as one undo step. `after` places the selections; it receives
    /// the change to map positions with.
    pub(crate) fn transact(
        &mut self,
        edits: impl IntoIterator<Item = (Range<usize>, Arc<str>)>,
        kind: EditKind,
        after: impl FnOnce(&ChangeSet) -> Selections,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if !self.accepts_typing() {
            return Ok(());
        }
        self.sync(cx);
        let fitted = self.fit_to_tables(edits.into_iter().collect());
        self.transact_fitted(fitted, kind, after, cx)
    }

    /// Like [`transact`](Self::transact) with edits that [`fit_to_tables`](Self::fit_to_tables)
    /// made. An edit in several parts leaves the caret after the first one.
    pub(crate) fn transact_fitted(
        &mut self,
        fitted: Vec<Edits>,
        kind: EditKind,
        after: impl FnOnce(&ChangeSet) -> Selections,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if !self.accepts_typing() {
            return Ok(());
        }
        let has_edits = !fitted.is_empty();
        let split_at = fitted.iter().any(|parts| parts.len() > 1).then(|| {
            let first = fitted.iter().filter_map(|parts| parts.first());
            first.map(|(range, _)| range.end).collect::<Vec<_>>()
        });
        let changes = ChangeSet::new(&self.display.text, fitted.into_iter().flatten())?;
        if has_edits && changes.is_empty() {
            return Ok(());
        }
        let after = match split_at {
            Some(ends) => {
                let mut carets = ends
                    .into_iter()
                    .map(|end| Selection::caret(changes.map_offset(end, Bias::Right)));
                carets
                    .next()
                    .map_or_else(Selections::default, |first| Selections::new(first, carets))
            }
            None => after(&changes),
        };
        self.commit(changes, kind, after, cx)
    }

    /// Applies a change that was made for the current text, as an undo step of its own, and selects
    /// `after`. A read-only editor leaves everything as it is.
    pub fn apply(
        &mut self,
        changes: ChangeSet,
        after: impl Into<Selections>,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        if self.read_only {
            return Ok(());
        }
        self.finish_composition(cx);
        self.sync(cx);
        self.commit(changes, EditKind::Other, after.into(), cx)
    }

    fn commit(
        &mut self,
        changes: ChangeSet,
        kind: EditKind,
        after: Selections,
        cx: &mut Context<Self>,
    ) -> Result<(), EditError> {
        let before = self.selections.clone();
        self.buffer.update(cx, |buffer, cx| {
            buffer.transact(changes, kind, before, after.clone(), cx)
        })?;
        self.sync(cx);
        self.select_and_show(after, cx);
        Ok(())
    }

    /// Replaces every selection with `text` and puts a caret after each.
    pub fn insert(&mut self, text: &str, kind: EditKind, cx: &mut Context<Self>) {
        self.sync(cx);
        let text: Arc<str> = self.with_own_line_breaks(text, cx).into();
        let edits = self
            .selections
            .iter()
            .map(|selection| (selection.range(), text.clone()))
            .collect::<Vec<_>>();
        report(self.transact(edits, kind, carets_after(self.selections.clone()), cx));
    }

    /// `text` with the line breaks of the buffer, or with spaces for them in a single line.
    pub(crate) fn with_own_line_breaks<'a>(&self, text: &'a str, cx: &App) -> Cow<'a, str> {
        if !text.contains(['\n', '\r']) {
            text.into()
        } else if self.is_single_line() {
            LineEnding::Lf.normalize(text).replace('\n', " ").into()
        } else {
            self.buffer.read(cx).line_ending().normalize(text).into()
        }
    }

    pub fn undo(&mut self, cx: &mut Context<Self>) {
        self.restore(cx, Buffer::undo);
    }

    pub fn redo(&mut self, cx: &mut Context<Self>) {
        self.restore(cx, Buffer::redo);
    }

    fn restore(
        &mut self,
        cx: &mut Context<Self>,
        step: impl FnOnce(&mut Buffer, &mut Context<Buffer>) -> Option<Selections>,
    ) {
        if self.read_only {
            return;
        }
        self.finish_composition(cx);
        let restored = self.buffer.update(cx, step);
        self.sync(cx);
        if let Some(selections) = restored {
            self.select_and_show(selections, cx);
        }
    }

    /// The height of the whole document, padding included. Lines that were never on the screen
    /// count with an estimate.
    pub fn content_height(&self) -> Pixels {
        let height = self.frame.as_ref().map(|frame| frame.bounds.size.height);
        let below = self.space_below(height.unwrap_or_default());
        self.heights.total() + self.space_above() + below
    }

    /// The space below the last line in an editor of some height. The last line reaches the middle
    /// when the caret stays there.
    fn space_below(&self, height: Pixels) -> Pixels {
        let padding = self.display.style.padding.bottom;
        if self.centers_caret {
            padding.max((height - self.covered_top) / 2.)
        } else {
            padding
        }
    }

    /// Keeps the line with the caret near the middle as the caret moves, which is easier on the
    /// eyes in a long text.
    pub fn set_centers_caret(&mut self, centers_caret: bool, cx: &mut Context<Self>) {
        if self.centers_caret != centers_caret {
            self.centers_caret = centers_caret;
            cx.notify();
        }
    }

    /// The space above the first line, which scrolls with the text.
    fn space_above(&self) -> Pixels {
        self.covered_top + self.display.style.padding.top
    }

    /// Tells how much of the editor's top something else covers, such as a toolbar. The text starts
    /// below it, scrolls under it, and a caret that has to be visible stays out of it.
    pub fn set_covered_top(&mut self, height: Pixels, cx: &mut Context<Self>) {
        let before = std::mem::replace(&mut self.covered_top, height);
        if before != height {
            self.scroll.y += height - before;
            cx.notify();
        }
    }

    pub(crate) fn covered_top(&self) -> Pixels {
        self.covered_top
    }

    /// The distance from the top of the document to the top of the editor.
    pub fn scroll_top(&self) -> Pixels {
        self.heights.top(self.scroll.row) + self.space_above() - self.scroll.y
    }

    /// How far the editor can scroll. Nothing before the first frame.
    pub fn scroll_range(&self) -> Pixels {
        let shown = self.frame.as_ref().map(|frame| frame.bounds.size.height);
        shown.map_or(Pixels::ZERO, |shown| {
            (self.content_height() - shown).max(Pixels::ZERO)
        })
    }

    pub fn scroll_to(&mut self, top: Pixels, cx: &mut Context<Self>) {
        self.scroll_request = Some(ScrollRequest::To(top));
        cx.notify();
    }

    pub fn scroll_by(&mut self, delta: Pixels, cx: &mut Context<Self>) {
        self.scroll_request = Some(match self.scroll_request {
            Some(ScrollRequest::By(pending)) => ScrollRequest::By(pending + delta),
            Some(ScrollRequest::To(top)) => ScrollRequest::To(top + delta),
            Some(ScrollRequest::Show(_)) | None => ScrollRequest::By(delta),
        });
        cx.notify();
    }

    /// Scrolls text that does not wrap. The next frame keeps it within its text.
    pub(crate) fn scroll_sideways_by(&mut self, delta: Pixels, cx: &mut Context<Self>) {
        self.scroll_left += delta;
        cx.notify();
    }

    /// Where the text starts, relative to the column, of which `width` can be seen. Text that does
    /// not wrap scrolls as little as needed to show the caret at `shown`.
    pub(crate) fn place_sideways(
        &mut self,
        viewport: &Viewport,
        shown: Option<usize>,
        width: Pixels,
    ) -> Pixels {
        if self.display.wraps() {
            self.scroll_left = Pixels::ZERO;
            return Pixels::ZERO;
        }
        let caret_width = self.display.style.caret_width;
        let known = if self.is_single_line() {
            Pixels::ZERO..width
        } else {
            self.extent.start..self.extent.end.max(width)
        };
        let lines = &viewport.lines;
        self.extent = lines.iter().fold(known, |known, line| {
            let line = line.layout.extent();
            known.start.min(line.start)..known.end.max(line.end + caret_width)
        });
        let shown = shown.and_then(|offset| {
            let line = lines.iter().find(|line| line.span.contains(offset))?;
            Some((line, offset - line.span.range.start))
        });
        if let Some((line, offset)) = shown {
            let x = line.layout.caret(offset, Bias::Right).x;
            let last = (x + caret_width - width).min(x);
            self.scroll_left = self.scroll_left.clamp(last, x);
        }
        let last = self.extent.end - width;
        self.scroll_left = self.scroll_left.clamp(self.extent.start, last);
        -self.scroll_left
    }

    /// Scrolls as little as needed to show the character at `offset`.
    pub fn scroll_to_offset(&mut self, offset: usize, cx: &mut Context<Self>) {
        let offset = self.display.text.clip_offset(offset, Bias::Left);
        let offset = offset.max(self.display.start);
        self.scroll_request = Some(ScrollRequest::Show(offset));
        cx.notify();
    }

    /// The text of a range as it shows, without what decorations hide.
    pub fn visible_text(&self, range: Range<usize>) -> String {
        self.display.visible_text(range)
    }

    /// The text of the lines that were on the screen in the last frame.
    pub fn visible_range(&self) -> Option<Range<usize>> {
        let lines = &self.frame.as_ref()?.lines;
        Some(lines.first()?.span.range.start..lines.last()?.span.range.end)
    }

    /// The numbers beside the lines that were on the screen in the last frame.
    pub fn visible_line_numbers(&self) -> Vec<usize> {
        let numbered = self.frame.iter().filter(|_| self.has_line_numbers());
        let lines = numbered.flat_map(|frame| &frame.lines);
        lines.map(VisibleLine::number).collect()
    }

    pub(crate) fn has_line_numbers(&self) -> bool {
        self.display.style.line_numbers.is_some() && !self.is_single_line()
    }

    /// The bounds in the window of the caret at `offset`, when its line is on the screen.
    pub fn caret_bounds(&self, offset: usize, affinity: Bias) -> Option<Bounds<Pixels>> {
        let frame = self.frame.as_ref()?;
        let line = frame
            .lines
            .iter()
            .find(|line| line.span.range.start <= offset && offset <= line.span.range.end)?;
        let caret = line.layout.caret(offset - line.span.range.start, affinity);
        Some(Bounds {
            origin: frame.origin + gpui::point(caret.x, line.y + caret.top),
            size: gpui::size(self.display.style.caret_width, caret.height),
        })
    }

    /// The caret position nearest to a point in the window.
    pub fn offset_for_position(&self, position: Point<Pixels>) -> Option<(usize, Bias)> {
        let frame = self.frame.as_ref()?;
        let position = position - frame.origin;
        let index = frame
            .lines
            .partition_point(|line| line.y + line.layout.height <= position.y)
            .min(frame.lines.len().checked_sub(1)?);
        let line = &frame.lines[index];
        let (offset, affinity) = line.offset_at(position.x, position.y - line.y);
        Some((self.display.clip(offset, Bias::Left), affinity))
    }

    pub(crate) fn heights(&self) -> &HeightMap {
        &self.heights
    }

    pub(crate) fn widget_sizes(&self) -> &WidgetSizes {
        &self.widget_sizes
    }

    pub(crate) fn begin_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ViewportInput {
        self.sync(cx);
        let rem_size = window.rem_size();
        let (column_left, wrap_width) = self.text_column(bounds.size.width, window);
        if wrap_width != self.display.wrap_width || rem_size != self.display.rem_size {
            self.display.wrap_width = wrap_width;
            self.display.rem_size = rem_size;
            self.average_char_width = None;
        }
        if self.average_char_width.is_none() {
            let text = &self.display.style.text;
            let font_id = window.text_system().resolve_font(&text.font());
            let font_size = text.font_size.to_pixels(rem_size);
            let char_width = window
                .text_system()
                .layout_width(font_id, font_size, 'n')
                .max(px(1.));
            self.average_char_width = Some(char_width);
            self.extent = Pixels::ZERO..Pixels::ZERO;
            let rows = 0..self.display.text.line_count();
            let heights = self
                .display
                .estimate_heights(rows, char_width, &self.widget_sizes);
            self.heights = HeightMap::new(heights);
        }
        // The text may have come to start below what was to show.
        let request = self.scroll_request.take().map(|request| match request {
            ScrollRequest::Show(offset) => ScrollRequest::Show(offset.max(self.display.start)),
            ScrollRequest::By(_) | ScrollRequest::To(_) => request,
        });
        ViewportInput {
            is_reading: self.is_reading,
            editor: cx.entity(),
            display: self.display.clone(),
            selections: self.selections.clone(),
            heights: self.heights.clone(),
            widget_sizes: self.display.has_tables().then(|| self.widget_sizes.clone()),
            scroll: self.scroll,
            request,
            height: bounds.size.height,
            covered_top: self.covered_top,
            centers_caret: self.centers_caret,
            space_below: self.space_below(bounds.size.height),
            column_left,
        }
    }

    /// The left edge and the width of the text column in an editor of some width. Line numbers push
    /// the column to the right when the margin is too narrow for them.
    pub fn text_column(&self, width: Pixels, window: &Window) -> (Pixels, Pixels) {
        let style = &self.display.style;
        let available = width - style.padding.left - style.padding.right;
        let column = style
            .max_text_width
            .map_or(available, |max| available.min(max));
        let left = style.padding.left + ((available - column) / 2.).max(Pixels::ZERO);
        let numbers = LineNumbers::new(self, window).map(|numbers| numbers.margin());
        let pushed = numbers.map_or(left, |margin| left.max(margin));
        let column = column.min(width - pushed - style.padding.right);
        (pushed, column.max(px(1.)))
    }

    pub(crate) fn finish_frame(
        &mut self,
        bounds: Bounds<Pixels>,
        origin: Point<Pixels>,
        viewport: &Viewport,
        cx: &mut Context<Self>,
    ) {
        self.scroll = viewport.scroll;
        let mut is_resized = false;
        for (widget, size) in &viewport.measured {
            is_resized |= self.widget_sizes.insert(widget.clone(), *size) != Some(*size);
        }
        let is_table_resized = is_resized && self.display.has_tables();
        if is_table_resized || viewport.measured_cells.is_unfinished {
            // Columns are as wide as the widgets were when the frame began.
            let editor = cx.weak_entity();
            cx.defer(move |cx| {
                editor
                    .update(cx, |_, cx| cx.notify())
                    .unwrap_or_else(|error| log::debug!("the editor is gone: {error}"));
            });
        }
        for line in &viewport.lines {
            let rows = line.span.rows.clone();
            let mut heights = SmallVec::<[Pixels; 4]>::from_elem(Pixels::ZERO, rows.len());
            heights[0] = line.layout.height;
            let cells = self
                .heights
                .row(rows.start)
                .and_then(|row| row.cells.clone());
            let is_known = rows
                .clone()
                .zip(&heights)
                .all(|(row, height)| self.heights.height(row) == Some(*height));
            if !is_known {
                self.heights.splice(rows.clone(), heights);
                if let Some(cells) = cells {
                    self.heights.set_cells(rows.start, cells);
                }
            }
        }
        for (row, cells) in &viewport.measured_cells.rows {
            self.heights.set_cells(*row, cells.clone());
        }
        let before = self.visible_range();
        self.frame = Some(Frame {
            bounds,
            origin,
            lines: viewport.lines.clone(),
        });
        self.use_frame_for_tables();
        let after = self.visible_range();
        if before != after
            && let Some(range) = after
        {
            cx.emit(EditorEvent::ViewportChanged(range));
        }
    }
}

/// Places a caret after the replacement of each selection.
pub(crate) fn carets_after(selections: Selections) -> impl FnOnce(&ChangeSet) -> Selections {
    move |changes| {
        selections.transform(|selection| {
            let end = changes.map_offset(selection.range().end, Bias::Right);
            Selection::caret(end).with_affinity(Bias::Left)
        })
    }
}

pub(crate) fn report(result: Result<(), EditError>) {
    if let Err(error) = result {
        log::error!("edit rejected: {error}");
    }
}
