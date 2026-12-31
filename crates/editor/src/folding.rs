use crate::{
    change::Bias,
    decoration::{Decoration, DecorationError, DecorationSet},
    display::{LayerId, LineSpan},
    selection::{Selection, Selections},
    view::Editor,
    viewport::VisibleLine,
    widget::Widget,
};
use gpui::{
    AnyElement, App, AvailableSpace, Context, Entity, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div, point,
};
use std::{ops::Range, rc::Rc};

pub(crate) const FOLDS: LayerId = LayerId(0);

type Foldable = dyn Fn(Range<usize>, &App) -> Option<Range<usize>>;
type Control = dyn Fn(&FoldControl, &mut Window, &mut App) -> AnyElement;

/// Which lines can be folded, and the control beside them.
pub struct Folding {
    foldable: Box<Foldable>,
    control: Box<Control>,
}

/// What the control beside a line is for. Give its element an id that is made from the range.
pub struct FoldControl {
    pub editor: Entity<Editor>,
    /// What the control folds or opens.
    pub range: Range<usize>,
    pub is_folded: bool,
}

impl Folding {
    /// `foldable` gets the range of a line and tells what is folded from there, which starts at the
    /// end of the line. `control` draws the control beside the line under the pointer and beside
    /// every folded line.
    pub fn new(
        foldable: impl Fn(Range<usize>, &App) -> Option<Range<usize>> + 'static,
        control: impl Fn(&FoldControl, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            foldable: Box::new(foldable),
            control: Box::new(control),
        }
    }
}

impl Editor {
    /// Shows controls that fold lines. Without them, [`fold`](Self::fold) still works.
    pub fn set_folding(&mut self, folding: Option<Folding>, cx: &mut Context<Self>) {
        self.folding = folding.map(Rc::new);
        cx.notify();
    }

    /// Collapses ranges into a placeholder. Moving a caret into a fold opens it.
    pub fn fold(
        &mut self,
        ranges: impl IntoIterator<Item = Range<usize>>,
        cx: &mut Context<Self>,
    ) -> Result<(), DecorationError> {
        self.sync(cx);
        let existing = self.folded_ranges();
        let mut folds = self
            .decorations(FOLDS)
            .into_iter()
            .flat_map(DecorationSet::iter)
            .map(|fold| fold.to_decoration())
            .collect::<Vec<_>>();
        for range in ranges {
            if !existing.contains(&range) {
                let id = self.next_id();
                folds.push(Decoration::replace(range, placeholder(id)));
            }
        }
        let folds = DecorationSet::new(&self.display.text, folds)?;
        self.set_decorations(FOLDS, folds, cx);
        let selections = self.selections.transform(|selection| {
            let head = self.display.clip(selection.head, Bias::Left);
            let anchor = self.display.clip(selection.anchor, Bias::Left);
            Selection::new(anchor, head).with_affinity(selection.affinity)
        });
        self.set_selections_without_scrolling(selections, cx);
        Ok(())
    }

    /// Opens the folds that overlap or touch `range`.
    pub fn unfold(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.unfold_where(
            |fold| fold.start <= range.end && fold.end >= range.start,
            cx,
        );
    }

    /// Opens the folds that `opens` answers for. Folds inside of them stay closed.
    pub fn unfold_where(&mut self, opens: impl Fn(&Range<usize>) -> bool, cx: &mut Context<Self>) {
        self.open_folds(opens);
        cx.notify();
    }

    pub fn folded_ranges(&self) -> Vec<Range<usize>> {
        self.decorations(FOLDS)
            .into_iter()
            .flat_map(DecorationSet::iter)
            .map(|fold| fold.range())
            .collect()
    }

    /// The outermost fold that starts on the line that `offset` is drawn in.
    pub fn fold_at(&self, offset: usize) -> Option<Range<usize>> {
        let row = self.snapshot().row_at(offset);
        self.fold_on(&self.display.line_at(row))
    }

    fn fold_on(&self, line: &LineSpan) -> Option<Range<usize>> {
        self.decorations(FOLDS)?
            .touching(line.range.clone())
            .map(|fold| fold.range())
            .filter(|fold| fold.start >= line.range.start)
            .min_by_key(|fold| (fold.start, std::cmp::Reverse(fold.end)))
    }

    pub(crate) fn unfold_around(&mut self, selections: &Selections) {
        self.open_folds(|fold| {
            selections.iter().any(|selection| {
                [selection.anchor, selection.head]
                    .iter()
                    .any(|end| fold.start < *end && *end < fold.end)
            })
        });
    }

    fn open_folds(&mut self, opens: impl Fn(&Range<usize>) -> bool) {
        let opened = self
            .folded_ranges()
            .into_iter()
            .filter(&opens)
            .collect::<Vec<_>>();
        if opened.is_empty() {
            return;
        }
        for layer in &mut self.display.layers {
            if layer.id == FOLDS {
                layer.decorations = layer.decorations.filter(|range| !opens(&range));
            }
        }
        self.invalidate_heights(opened);
    }

    /// Opens the folds that deleting `ranges` would take text from, so that nothing is deleted
    /// unseen. Tells whether there were any.
    pub(crate) fn open_folds_in(
        &mut self,
        ranges: &[Range<usize>],
        cx: &mut Context<Self>,
    ) -> bool {
        let is_reached = |fold: &Range<usize>| {
            let mut ranges = ranges.iter();
            ranges.any(|range| range.start < fold.end && fold.start < range.end)
        };
        let has_folds = self.folded_ranges().iter().any(is_reached);
        if has_folds {
            self.unfold_where(is_reached, cx);
        }
        has_folds
    }

    pub(crate) fn hover_line(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if self.folding.is_none() {
            return;
        }
        let row = self.frame.as_ref().and_then(|frame| {
            let is_inside = frame.bounds.contains(&position);
            let line =
                is_inside.then(|| line_under(&frame.lines, position.y - frame.origin.y))??;
            Some(line.span.rows.start)
        });
        if self.hovered_row != row {
            self.hovered_row = row;
            cx.notify();
        }
    }
}

fn line_under(lines: &[VisibleLine], y: Pixels) -> Option<&VisibleLine> {
    lines
        .iter()
        .find(|line| (line.y..line.y + line.layout.height).contains(&y))
}

/// Puts a control beside the folded lines and the one under the pointer. `origin` is the corner of
/// the editor, and the text starts at `column_left` from it.
pub(crate) fn place_fold_controls(
    editor: &Entity<Editor>,
    lines: &[VisibleLine],
    origin: Point<Pixels>,
    column_left: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let view = editor.read(cx);
    let Some(folding) = view.folding.clone() else {
        return Vec::new();
    };
    let hovered = view.hovered_row;
    let foldable = lines
        .iter()
        .filter_map(|line| {
            let folded = view.fold_on(&line.span);
            let is_folded = folded.is_some();
            let range = folded.or_else(|| {
                let is_hovered = hovered == Some(line.span.rows.start);
                let line = view.snapshot().line_range(line.span.rows.start);
                is_hovered.then(|| (folding.foldable)(line, cx)).flatten()
            })?;
            Some((line, range, is_folded))
        })
        .collect::<Vec<_>>();
    let controls = foldable.into_iter().filter_map(|(line, range, is_folded)| {
        let control = FoldControl {
            editor: editor.clone(),
            range,
            is_folded,
        };
        let mut element = (folding.control)(&control, window, cx);
        let size = element.layout_as_root(AvailableSpace::min_size(), window, cx);
        if size.width > column_left {
            return None;
        }
        let middle = line.y + line.layout.first_row_middle();
        let place = point(column_left - size.width, middle - size.height / 2.);
        element.prepaint_at(origin + place, window, cx);
        Some(element)
    });
    controls.collect()
}

fn placeholder(id: usize) -> Widget {
    Widget::new(("fold", id), |context, _, _| {
        let editor = context.editor.clone();
        let range = context.range.clone();
        let label = div()
            .id("placeholder")
            .px_1()
            .rounded_sm()
            .bg(context.text_style.color.opacity(0.12))
            .text_color(context.text_style.color.opacity(0.7))
            .cursor_pointer()
            .block_mouse_except_scroll()
            .child("…")
            .on_click(move |_, _, cx| {
                editor.update(cx, |editor, cx| {
                    editor.unfold_where(|fold| *fold == range, cx);
                });
            });
        div().px_1().child(label).into_any_element()
    })
}
