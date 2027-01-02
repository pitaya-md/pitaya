//! Moving, selecting, searching and scrolling.

use editor::{FindOptions, FindQuery, Selection, Selections, Snapshot};
use gpui::{Context, Window};
use language::tr;
use std::ops::Range;

use crate::{
    Ends, Mode, Vim,
    command::{FindChar, InsertAt, Motion, Object, Place, Scroll, VisualKind},
    registers::{Reach, Search, shared},
    text::{Span, Text},
};

/// How many rows stay on the screen when the next page shows.
const ROWS_KEPT: usize = 2;

impl Vim {
    pub(crate) fn go(
        &mut self,
        motion: Motion,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.snapshot(cx);
        if self.is_visual() {
            let Some(target) = self.resolve(motion, count, self.ends.head, window, cx) else {
                self.is_stuck = true;
                return;
            };
            self.ends.head = self.text(&snapshot, cx).on_character(target);
            self.show_visual(cx);
            return;
        }
        let from = self.head(cx);
        let selections = self.editor.read(cx).selections().clone();
        let mut is_stuck = true;
        let mut moved = selections.iter().map(|selection| {
            let target = self.resolve(motion, count, selection.head, window, cx);
            is_stuck &= target.is_none();
            Selection::caret(target.unwrap_or(selection.head))
        });
        if let Some(first) = moved.next() {
            let others = moved.collect::<Vec<_>>();
            self.select(Selections::new(first, others), cx);
        }
        self.is_stuck |= is_stuck;
        self.moved_from(from, motion, cx);
    }

    /// Where a motion leads. `None` when it cannot go there.
    pub(crate) fn resolve(
        &mut self,
        motion: Motion,
        count: Option<usize>,
        from: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let times = count.unwrap_or(1);
        match motion {
            Motion::Up | Motion::Down => {
                let is_alone = self.editor.read(cx).selections().len() == 1 || self.is_visual();
                let column = self.column.filter(|_| is_alone);
                let column = column.unwrap_or_else(|| text.column(from));
                self.column = Some(column);
                let editor = self.editor.read(cx);
                let from_row = text.row(from);
                let mut row = from_row;
                for _ in 0..times {
                    let rows = editor.rows_drawn_with(row);
                    if motion == Motion::Down && rows.end <= text.last_row() {
                        row = rows.end;
                    } else if motion == Motion::Up && rows.start > text.first_row() {
                        let above = rows.start - 1;
                        let is_folded = editor.fold_at(text.line(above).start).is_some();
                        row = if is_folded {
                            editor.rows_drawn_with(above).start
                        } else {
                            above
                        };
                    }
                }
                (row != from_row).then(|| text.on_character(text.at_column(row, column)))
            }
            Motion::RowUp | Motion::RowDown => {
                let kept = self.row_goal.filter(|kept| kept.head == from);
                let selection = kept.unwrap_or(Selection::caret(from));
                let rows = isize::try_from(times).unwrap_or(isize::MAX);
                let rows = if motion == Motion::RowUp { -rows } else { rows };
                let editor = self.editor.read(cx);
                let mut moved = editor.moved_by_rows(selection, rows, window);
                moved.head = text.on_character(moved.head);
                self.row_goal = Some(moved);
                Some(moved.head)
            }
            Motion::LineEnd => {
                self.column = Some(usize::MAX);
                text.target(motion, from, count)
            }
            Motion::Char(find) => {
                shared(cx).find = Some(find);
                text.target(motion, from, count)
            }
            Motion::RepeatChar { is_reversed } => {
                let find = shared(cx).find?;
                let find = FindChar {
                    is_forward: find.is_forward != is_reversed,
                    ..find
                };
                text.find_char(from, find, times, true)
            }
            Motion::Screen(place) => {
                let visible = self.editor.read(cx).visible_range()?;
                let (first, last) = (text.row(visible.start), text.row(visible.end));
                let row = match place {
                    Place::Top => (first + times - 1).min(last),
                    Place::Middle => (first + last) / 2,
                    Place::Bottom => last.saturating_sub(times - 1).max(first),
                };
                Some(text.first_nonblank(row))
            }
            Motion::Mark { name, by_line } => {
                let offset = self.marked(name)?;
                Some(if by_line {
                    text.first_nonblank(text.row(offset))
                } else {
                    offset
                })
            }
            Motion::SearchWord {
                is_forward,
                is_whole,
            } => {
                let word = text.word_at(from)?;
                shared(cx).search = Some(Search {
                    pattern: snapshot.slice(word.clone()).into_owned(),
                    is_forward,
                    options: FindOptions {
                        whole_words: is_whole,
                        ..FindOptions::default()
                    },
                });
                self.search(word.start, true, times, cx)
            }
            Motion::RepeatSearch { is_reversed } => self.search(from, !is_reversed, times, cx),
            _ => text.target(motion, from, count),
        }
    }

    /// Marks what the last search finds, and answers where it goes from an offset. It goes on at
    /// the other end of the text.
    fn search(
        &mut self,
        from: usize,
        is_same_way: bool,
        count: usize,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        let Some(search) = shared(cx).search.clone() else {
            self.show_message(tr!("There is no last search"), cx);
            return None;
        };
        let matches = self.find(&search, cx);
        if matches.is_empty() {
            self.show_message(tr!("Not found: {pattern}", pattern = search.pattern), cx);
            return None;
        }
        let steps = count - 1;
        let length = matches.len();
        let index = if search.is_forward == is_same_way {
            let next = matches.partition_point(|found| found.start <= from);
            (next + steps) % length
        } else {
            let before = matches.partition_point(|found| found.start < from);
            (before + length - 1 + length - steps % length) % length
        };
        Some(matches[index].start)
    }

    /// Marks in the text what a search finds.
    pub(crate) fn find(&self, search: &Search, cx: &mut Context<Self>) -> Vec<Range<usize>> {
        let snapshot = self.snapshot(cx);
        let start = self.text(&snapshot, cx).start;
        let query = FindQuery::new(&search.pattern, search.options).or_else(|_| {
            let literal = FindOptions {
                is_regex: false,
                ..search.options
            };
            FindQuery::new(&search.pattern, literal)
        });
        let matches = match query {
            Ok(Some(query)) => query.find(&snapshot, start),
            _ => Vec::new(),
        };
        self.mark_found(&snapshot, matches.clone(), cx);
        matches
    }

    pub(crate) fn mark_found(
        &self,
        snapshot: &Snapshot,
        matches: Vec<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |editor, cx| editor.set_matches(snapshot, matches, cx));
    }

    pub(crate) fn toggle_visual(&mut self, kind: VisualKind, cx: &mut Context<Self>) {
        let head = self.head(cx);
        if self.visual_kind() == Some(kind) {
            self.leave_visual(cx);
            self.select(Selection::caret(head), cx);
            return;
        }
        if !self.is_visual() {
            self.ends = Ends { anchor: head, head };
        }
        self.set_mode(visual_mode(kind), cx);
        self.show_visual(cx);
    }

    /// Selects what the two ends cover in the editor.
    pub(crate) fn show_visual(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.visual_kind() else {
            return;
        };
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let Ends { anchor, head } = self.ends;
        let is_reversed = head < anchor;
        let mut spans = self.visual_spans(kind, &text);
        if kind == VisualKind::Block && text.row(head) > text.row(anchor) {
            spans.reverse();
        }
        let is_reversed = match kind {
            VisualKind::Block => text.column(head) < text.column(anchor),
            _ => is_reversed,
        };
        let mut selections = spans.into_iter().map(|span| {
            if is_reversed {
                Selection::new(span.range.end, span.range.start)
            } else {
                Selection::new(span.range.start, span.range.end)
            }
        });
        if let Some(first) = selections.next() {
            self.select(Selections::new(first, selections), cx);
        }
    }

    /// Keeps the selection for `gv` and goes to Normal mode. The caller places the caret.
    pub(crate) fn leave_visual(&mut self, cx: &mut Context<Self>) {
        if self.is_visual() {
            self.follow_text(cx);
            self.places.last_visual = Some((self.mode, self.ends));
            self.set_mode(Mode::Normal, cx);
        }
    }

    pub(crate) fn select_last(&mut self, cx: &mut Context<Self>) {
        self.follow_text(cx);
        let Some((mode, ends)) = self.places.last_visual else {
            return;
        };
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let map = |offset: usize| text.on_character(offset.min(text.end()));
        self.ends = Ends {
            anchor: map(ends.anchor),
            head: map(ends.head),
        };
        self.set_mode(mode, cx);
        self.show_visual(cx);
    }

    pub(crate) fn select_object(&mut self, object: Object, count: usize, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let Ends { anchor, head } = self.ends;
        let extends = anchor < head;
        let from = if extends { text.next(head) } else { head };
        let Some(span) = text.object(object, from.min(text.end()), count) else {
            return;
        };
        if span.range.is_empty() {
            return;
        }
        self.ends = Ends {
            anchor: if extends { anchor } else { span.range.start },
            head: text.previous(span.range.end),
        };
        if span.is_lines {
            self.set_mode(Mode::VisualLine, cx);
        }
        self.show_visual(cx);
    }

    /// What the selection covers, one range for each row of a block.
    pub(crate) fn visual_spans(&self, kind: VisualKind, text: &Text) -> Vec<Span> {
        let Ends { anchor, head } = self.ends;
        let (start, end) = (anchor.min(head), anchor.max(head));
        let (first, last) = (text.row(start), text.row(end));
        match kind {
            VisualKind::Chars => vec![Span {
                range: start..text.next(end),
                is_lines: false,
            }],
            VisualKind::Lines => vec![text.rows_span(first, last)],
            VisualKind::Block => {
                let columns = block_columns(self.ends, text);
                (first..=last)
                    .map(|row| Span {
                        range: text.at_column(row, columns.start)..text.at_column(row, columns.end),
                        is_lines: false,
                    })
                    .collect()
            }
        }
    }

    /// Where `I` and `A` put the carets for a selection.
    pub(crate) fn visual_carets(&self, kind: VisualKind, at: InsertAt, text: &Text) -> Vec<usize> {
        let is_after = at == InsertAt::AfterCaret;
        let spans = self.visual_spans(kind, text);
        if kind != VisualKind::Block {
            let range = &spans[0].range;
            return vec![if is_after { range.end } else { range.start }];
        }
        let columns = block_columns(self.ends, text);
        let rows = spans.iter().filter(|span| {
            let row = text.row(span.range.start);
            is_after || text.column(text.line(row).end) > columns.start
        });
        rows.map(|span| {
            if is_after {
                span.range.end
            } else {
                span.range.start
            }
        })
        .collect()
    }

    pub(crate) fn reach(&self, cx: &gpui::App) -> Option<Reach> {
        let kind = self.visual_kind()?;
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let Ends { anchor, head } = self.ends;
        let (start, end) = (anchor.min(head), anchor.max(head));
        let rows = text.row(end) - text.row(start);
        let columns = if kind == VisualKind::Block {
            block_columns(self.ends, &text).len()
        } else if rows == 0 {
            text.column(end) - text.column(start) + 1
        } else {
            text.column(end) + 1
        };
        Some(Reach {
            kind,
            rows,
            columns,
        })
    }

    /// Selects as much from the caret as a selection had before.
    pub(crate) fn reach_again(&mut self, reach: Reach, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let anchor = self.head(cx);
        let row = (text.row(anchor) + reach.rows).min(text.last_row());
        let is_from_caret = reach.kind == VisualKind::Block || reach.rows == 0;
        let first = if is_from_caret {
            text.column(anchor)
        } else {
            0
        };
        let head = text.at_column(row, first + reach.columns - 1);
        self.ends = Ends {
            anchor,
            head: text.on_character(head),
        };
        self.set_mode(visual_mode(reach.kind), cx);
    }

    pub(crate) fn scroll(
        &mut self,
        scroll: Scroll,
        count: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self.editor.read(cx);
        let page = editor.page_rows(window);
        let (rows, is_down) = match scroll {
            Scroll::HalfPage { is_down } => (count.unwrap_or((page / 2).max(1)), is_down),
            Scroll::Page { is_down } => {
                let rows = page.saturating_sub(ROWS_KEPT).max(1);
                (rows * count.unwrap_or(1), is_down)
            }
            Scroll::Line { is_down } => {
                let line = editor.style().text.line_height_in_pixels(window.rem_size());
                let distance = line * count.unwrap_or(1) as f32;
                let distance = if is_down { distance } else { -distance };
                self.editor
                    .update(cx, |editor, cx| editor.scroll_by(distance, cx));
                return;
            }
            Scroll::Caret(place) => {
                let part = match place {
                    Place::Top => 0.,
                    Place::Middle => 0.5,
                    Place::Bottom => 1.,
                };
                let head = self.head(cx);
                self.editor
                    .update(cx, |editor, cx| editor.scroll_row_to(head, part, cx));
                return;
            }
        };
        let motion = if is_down {
            Motion::RowDown
        } else {
            Motion::RowUp
        };
        self.go(motion, Some(rows), window, cx);
    }
}

fn visual_mode(kind: VisualKind) -> Mode {
    match kind {
        VisualKind::Chars => Mode::Visual,
        VisualKind::Lines => Mode::VisualLine,
        VisualKind::Block => Mode::VisualBlock,
    }
}

fn block_columns(ends: Ends, text: &Text) -> Range<usize> {
    let (anchor, head) = (text.column(ends.anchor), text.column(ends.head));
    anchor.min(head)..anchor.max(head) + 1
}
