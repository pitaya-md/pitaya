//! Folds the lines of a note.

use super::{LivePreview, Preview};
use editor::{Bias, Editor, FoldControl, Folding, Transaction};
use gpui::{App, Context, WeakEntity};
use std::ops::Range;

impl Preview {
    /// Everything that can be folded, in order. Folds are inside of each other or apart.
    pub fn foldable(&self) -> Vec<Range<usize>> {
        note_text::foldable(self.source(), self.document())
    }

    /// What is folded from a line, when it can be. The longest when there are several.
    pub fn foldable_at(&self, line: Range<usize>) -> Option<Range<usize>> {
        note_text::foldable_at(self.source(), self.document(), line)
    }
}

impl LivePreview {
    /// Everything that can be folded. Nothing while a large note is being parsed.
    pub fn foldable(&self) -> Vec<Range<usize>> {
        let Some(preview) = self.current() else {
            return Vec::new();
        };
        let mut folds = preview.foldable();
        for (_, added) in &self.added_folds {
            for fold in added.iter().filter(|fold| self.shows(fold, preview)) {
                if let Err(index) = folds.binary_search_by_key(&fold.start, |known| known.start) {
                    folds.insert(index, fold.clone());
                }
            }
        }
        folds
    }

    /// Folds that something else than Markdown finds, such as a plugin. They follow the text until
    /// `source` gives new ones. A line that Markdown can fold stays as it is.
    ///
    /// Each starts at the end of a line and ends at the end of a later one.
    pub fn set_added_folds(
        &mut self,
        source: u32,
        folds: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let index = self
            .added_folds
            .binary_search_by_key(&source, |known| known.0);
        match index {
            Ok(index) if self.added_folds[index].1 == folds => return,
            Ok(index) if folds.is_empty() => {
                self.added_folds.remove(index);
            }
            Ok(index) => self.added_folds[index].1 = folds,
            Err(_) if folds.is_empty() => return,
            Err(index) => self.added_folds.insert(index, (source, folds)),
        }
        self.drop_stale_folds(cx);
        cx.notify();
    }

    pub(super) fn move_added_folds(&mut self, change: &Transaction) {
        let text = &change.after;
        let edited: Vec<_> = change.changes.new_ranges().collect();
        let is_line_end = |offset| {
            let next = edited.partition_point(|range| range.end < offset);
            let is_edited = edited.get(next).is_some_and(|range| range.start <= offset);
            !is_edited || text.line_range(text.row_at(offset)).end == offset
        };
        for (_, folds) in &mut self.added_folds {
            for fold in folds.iter_mut() {
                let moved = |offset| change.changes.map_offset(offset, Bias::Right);
                *fold = moved(fold.start)..moved(fold.end);
            }
            folds.retain(|fold| {
                fold.start < fold.end && is_line_end(fold.start) && is_line_end(fold.end)
            });
        }
    }

    /// Whether the line of a fold is not in frontmatter that is hidden.
    fn shows(&self, fold: &Range<usize>, preview: &Preview) -> bool {
        self.shows_frontmatter || preview.body_start() <= fold.start
    }

    fn foldable_at(&self, line: Range<usize>) -> Option<Range<usize>> {
        let preview = self.current()?;
        preview.foldable_at(line.clone()).or_else(|| {
            self.added_folds.iter().find_map(|(_, folds)| {
                let index = folds.binary_search_by_key(&line.end, |fold| fold.start);
                let fold = &folds[index.ok()?];
                self.shows(fold, preview).then(|| fold.clone())
            })
        })
    }

    /// Folds or opens the lines with carets. A line that cannot be folded folds what it is in.
    pub fn toggle_folds(&mut self, cx: &mut Context<Self>) {
        let rows = self.selected_lines(cx);
        let open = self.folds_at(&rows, cx);
        if !open.is_empty() {
            self.open_folds(&open, cx);
            return;
        }
        let mut folds = Vec::new();
        for line in rows {
            let fold = self.foldable_at(line.clone()).or_else(|| {
                let around = self.foldable().into_iter();
                around
                    .filter(|fold| fold.start < line.start && line.end <= fold.end)
                    .max_by_key(|fold| fold.start)
            });
            folds.extend(fold.filter(|fold| !folds.contains(fold)));
        }
        self.fold(folds, cx);
    }

    /// Opens the lines with carets.
    pub fn unfold(&mut self, cx: &mut Context<Self>) {
        let rows = self.selected_lines(cx);
        let folds = self.folds_at(&rows, cx);
        self.open_folds(&folds, cx);
    }

    pub fn fold_all(&mut self, cx: &mut Context<Self>) {
        let mut folds = self.foldable();
        let mut end = 0;
        folds.retain(|fold| {
            let is_outermost = fold.start >= end;
            end = end.max(fold.end);
            is_outermost
        });
        self.fold(folds, cx);
    }

    pub fn unfold_all(&mut self, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.unfold_where(|_| true, cx));
    }

    /// Whether lines can be folded. They can at first. Without folding every fold opens.
    pub fn set_folding(&mut self, is_on: bool, cx: &mut Context<Self>) {
        self.folds = is_on;
        let folding = is_on.then(|| folding(cx.weak_entity()));
        self.editor
            .update(cx, |editor, cx| editor.set_folding(folding, cx));
        if !is_on {
            self.unfold_all(cx);
        }
    }

    fn selected_lines(&self, cx: &App) -> Vec<Range<usize>> {
        let editor = self.editor.read(cx);
        let text = editor.snapshot();
        let heads = editor.selections().iter().map(|selection| selection.head);
        heads
            .map(|head| text.line_range(text.row_at(head)))
            .collect()
    }

    fn folds_at(&self, lines: &[Range<usize>], cx: &App) -> Vec<Range<usize>> {
        let editor = self.editor.read(cx);
        let folds = lines.iter().filter_map(|line| editor.fold_at(line.start));
        folds.collect()
    }

    fn open_folds(&self, folds: &[Range<usize>], cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| {
            editor.unfold_where(|fold| folds.contains(fold), cx);
        });
    }

    fn fold(&self, folds: Vec<Range<usize>>, cx: &mut Context<Self>) {
        if !self.folds || folds.is_empty() {
            return;
        }
        let folded = self.editor.update(cx, |editor, cx| editor.fold(folds, cx));
        if let Err(error) = folded {
            log::error!("cannot fold the note: {error}");
        }
    }

    /// Opens the folds whose first line is not what can be folded any more.
    pub(super) fn drop_stale_folds(&self, cx: &mut Context<Self>) {
        if self.current().is_none() {
            return;
        }
        let editor = self.editor.read(cx);
        let text = editor.snapshot();
        let mut folds = editor.folded_ranges();
        folds.retain(|fold| {
            let line = text.line_range(text.row_at(fold.start));
            let foldable = self.foldable_at(line);
            foldable.is_none_or(|foldable| foldable.start != fold.start)
        });
        if !folds.is_empty() {
            self.open_folds(&folds, cx);
        }
    }
}

/// Lets the editor ask the preview what can be folded.
fn folding(preview: WeakEntity<LivePreview>) -> Folding {
    let foldable = {
        let preview = preview.clone();
        move |line: Range<usize>, cx: &App| {
            let preview = preview.upgrade()?;
            preview.read(cx).foldable_at(line)
        }
    };
    Folding::new(foldable, move |control, _, cx| {
        let style = preview.upgrade().map(|preview| {
            let style = &preview.read(cx).context.style;
            (style.parts.icon_size, style.parts.faint)
        });
        let (size, color) = style.unwrap_or_default();
        let FoldControl {
            editor,
            range,
            is_folded,
        } = control;
        let (editor, range, is_folded) = (editor.clone(), range.clone(), *is_folded);
        crate::blocks::fold_control(range.start, is_folded, size, color, move |cx| {
            editor.update(cx, |editor, cx| toggle(editor, &range, is_folded, cx));
        })
    })
}

fn toggle(editor: &mut Editor, range: &Range<usize>, is_folded: bool, cx: &mut Context<Editor>) {
    if is_folded {
        editor.unfold_where(|fold| fold == range, cx);
    } else if let Err(error) = editor.fold(std::iter::once(range.clone()), cx) {
        log::error!("cannot fold the line: {error}");
    }
}
