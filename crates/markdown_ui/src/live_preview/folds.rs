//! What can be folded in a note: sections, items of lists, quotes and code.

use super::{LivePreview, Preview};
use editor::{Bias, Editor, FoldControl, Folding, Transaction};
use gpui::{App, Context, WeakEntity};
use markdown::{Block, BlockKind, Piece};
use std::ops::Range;

/// Walks through blocks and finds what is folded from the lines they start on.
struct Folds<'a> {
    source: &'a str,
    piece: Piece<'a>,
    found: Vec<Range<usize>>,
}

impl Folds<'_> {
    /// Adds what is folded between the end of the line at `start` and `end`, unless it is blank.
    fn add(&mut self, start: usize, end: usize) {
        if let Some(fold) = after_line(self.source, start, end) {
            self.found.push(fold);
        }
    }

    /// `end` is where the blocks around these end. Headings only fold when they are inside of
    /// something, because the sections of a note go over several pieces.
    fn visit<'b>(&mut self, blocks: impl IntoIterator<Item = &'b Block>, end: Option<usize>) {
        let blocks = blocks.into_iter().collect::<Vec<_>>();
        for (index, block) in blocks.iter().enumerate() {
            let range = self.piece.resolve(block.span);
            match &block.kind {
                BlockKind::Heading(heading) => {
                    let Some(end) = end else { continue };
                    let next = blocks[index + 1..].iter().find(|next| {
                        matches!(&next.kind, BlockKind::Heading(next) if next.level <= heading.level)
                    });
                    let next = next.map(|next| self.piece.resolve(next.span).start);
                    let end = next.map_or(end, |next| line_start(self.source, next));
                    self.add(last_line(self.source, &range), end);
                }
                BlockKind::Code(code) if code.fence.is_some() => self.add(range.start, range.end),
                BlockKind::Quote(quote) => {
                    if quote.callout.is_none() {
                        self.add(range.start, range.end);
                    }
                    self.visit(&quote.children, Some(range.end));
                }
                BlockKind::Conflict(conflict) => {
                    let (local, remote) = conflict.sides();
                    let middle = conflict.separator.unwrap_or(conflict.closing);
                    self.visit(local, Some(self.piece.resolve(middle).start));
                    self.visit(remote, Some(self.piece.resolve(conflict.closing).start));
                }
                BlockKind::List(list) => {
                    for item in self.piece.items(list) {
                        let item_range = self.piece.resolve(item.span);
                        self.add(item_range.start, item_range.end);
                        self.visit(&item.children, Some(item_range.end));
                    }
                }
                BlockKind::FootnoteDefinition(note) => {
                    self.visit(&note.children, Some(range.end));
                }
                _ => {}
            }
        }
    }
}

fn line_start(source: &str, offset: usize) -> usize {
    source[..offset]
        .rfind('\n')
        .map_or(0, |line_feed| line_feed + 1)
}

/// Where the last line of a block starts that may end with a line break.
fn last_line(source: &str, block: &Range<usize>) -> usize {
    let text = source[block.clone()].trim_end();
    line_start(source, block.start + text.len()).max(block.start)
}

/// From the end of the line at `start` to `end`, without the line break there.
fn after_line(source: &str, start: usize, end: usize) -> Option<Range<usize>> {
    let hidden = &source[start..end];
    let line_feed = hidden.find('\n')?;
    if hidden[line_feed..].trim().is_empty() {
        return None;
    }
    let is_crlf = hidden[..line_feed].ends_with('\r');
    let from = start + line_feed - usize::from(is_crlf);
    let text = hidden.strip_suffix('\n').unwrap_or(hidden);
    let text = text.strip_suffix('\r').unwrap_or(text);
    Some(from..start + text.len())
}

impl Preview {
    /// Everything that can be folded, in order. Folds are inside of each other or apart.
    pub fn foldable(&self) -> Vec<Range<usize>> {
        self.foldable_in(0..self.source().len())
    }

    /// What is folded from a line, when it can be. The longest when there are several.
    pub fn foldable_at(&self, line: Range<usize>) -> Option<Range<usize>> {
        let folds = self.foldable_in(line.clone()).into_iter();
        folds
            .filter(|fold| line.start <= fold.start && fold.start <= line.end)
            .max_by_key(|fold| fold.end)
    }

    /// What can be folded in the pieces that `range` touches.
    fn foldable_in(&self, range: Range<usize>) -> Vec<Range<usize>> {
        let source = self.source();
        let mut found = Vec::new();
        for piece in self.document().pieces_in(range) {
            let mut folds = Folds {
                source,
                piece,
                found: std::mem::take(&mut found),
            };
            folds.visit(piece.blocks(), None);
            found = folds.found;
            for block in piece.blocks() {
                if let BlockKind::Heading(heading) = &block.kind {
                    let start = last_line(source, &piece.resolve(block.span));
                    let end = self.section_end(piece.resolve(block.span).end, heading.level);
                    found.extend(after_line(source, start, end));
                }
            }
        }
        found.sort_by_key(|fold| (fold.start, std::cmp::Reverse(fold.end)));
        found
    }

    /// Where the section ends that a heading of `level` starts before `after`.
    fn section_end(&self, after: usize, level: u8) -> usize {
        let len = self.source().len();
        let next = self.document().pieces_in(after..len).find_map(|piece| {
            let mut blocks = piece.blocks().iter();
            let next = blocks.find(|block| {
                let starts_later = piece.resolve(block.span).start >= after;
                let is_heading =
                    matches!(&block.kind, BlockKind::Heading(next) if next.level <= level);
                starts_later && is_heading
            })?;
            Some(piece.resolve(next.span).start)
        });
        next.map_or(len, |next| line_start(self.source(), next))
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
