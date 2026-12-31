//! Operators, registers and the other commands that change the text.

use editor::{Bias, ChangeSet};
use gpui::{Context, Window};
use std::{ops::Range, sync::Arc};

use crate::{
    Edits, Vim,
    command::{Command, Motion, Operator, Target, VisualKind},
    registers::{self, Reach, Register},
    text::{Span, Text},
};

impl Vim {
    pub(crate) fn operate(
        &mut self,
        operator: Operator,
        target: Target,
        command: &Command,
        reach: Option<Reach>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let carets = self.carets(cx);
        let kind = self.visual_kind().filter(|_| target == Target::Selection);
        let mut spans = match (target, kind) {
            (Target::Selection, Some(kind)) => self.visual_spans(kind, &text),
            _ => {
                let mut spans = Vec::new();
                for caret in &carets {
                    let span = self.span(operator, target, command, *caret, window, cx);
                    spans.extend(span);
                }
                spans
            }
        };
        if spans.is_empty() {
            return;
        }
        spans.sort_by_key(|span| span.range.start);
        spans.dedup_by(|next, kept| {
            let overlaps = next.range.start < kept.range.end || next.range == kept.range;
            if overlaps {
                kept.range.end = kept.range.end.max(next.range.end);
            }
            overlaps
        });
        self.leave_visual(cx);
        if let Operator::Delete | Operator::Change | Operator::Yank = operator {
            let pieces = spans
                .iter()
                .map(|span| text.snapshot.slice(span.range.clone()));
            let register = Register {
                text: pieces.collect::<Vec<_>>().join("\n").replace("\r\n", "\n"),
                kind: Some(match kind {
                    Some(VisualKind::Block) => VisualKind::Block,
                    _ if spans[0].is_lines => VisualKind::Lines,
                    _ => VisualKind::Chars,
                }),
            };
            let is_deletion = operator != Operator::Yank;
            registers::write(command.register, register, is_deletion, cx);
        }
        match operator {
            Operator::Yank => {
                let carets = spans.iter().zip(&carets).map(|(span, caret)| {
                    let row = text.row(span.range.start);
                    if target == Target::Lines {
                        *caret
                    } else if span.is_lines && kind.is_none() {
                        text.at_column(row, text.column(*caret))
                    } else {
                        span.range.start
                    }
                });
                self.select_carets(carets.collect(), cx);
            }
            Operator::Delete => self.delete(&spans, &text, cx),
            Operator::Change => {
                let ranges = spans.iter().map(|span| {
                    let indent = if span.is_lines {
                        text.indent(text.row(span.range.start)).len()
                    } else {
                        0
                    };
                    (span.range.start + indent).min(span.range.end)..span.range.end
                });
                let edits: Edits = ranges.map(|range| (range, "".into())).collect();
                self.start_inserting(*command, 1, String::new(), reach, cx);
                let starts: Vec<_> = edits.iter().map(|(range, _)| range.start).collect();
                self.edit(edits, |changes, _| mapped(&starts, changes), cx);
                self.mark_insertion(cx);
            }
            Operator::Indent | Operator::Outdent => {
                let times = if kind.is_some() { command.count() } else { 1 };
                self.shift(&spans, operator == Operator::Indent, times, &text, cx);
            }
            Operator::ToggleCase | Operator::Lowercase | Operator::Uppercase => {
                let edits = spans.iter().map(|span| {
                    let old = text.snapshot.slice(span.range.clone());
                    (span.range.clone(), with_case(&old, operator).into())
                });
                let starts: Vec<_> = spans.iter().map(|span| span.range.start).collect();
                self.edit(edits.collect(), |changes, _| mapped(&starts, changes), cx);
            }
        }
        if kind == Some(VisualKind::Block) && self.inserting.is_none() {
            self.keep_first_caret(cx);
        }
    }

    /// What an operator works on from one caret.
    fn span(
        &mut self,
        operator: Operator,
        target: Target,
        command: &Command,
        caret: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Span> {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let count = command.count();
        match target {
            Target::Selection => None,
            Target::Object(object) => text.object(object, caret, count),
            Target::Lines => {
                let editor = self.editor.read(cx);
                let first = text.row(caret);
                let mut last = editor.rows_drawn_with(first).end - 1;
                for _ in 1..count {
                    if last < text.last_row() {
                        last = editor.rows_drawn_with(last + 1).end - 1;
                    }
                }
                Some(text.rows_span(first, last))
            }
            Target::Motion(Motion::Word { is_big })
                if operator == Operator::Change && text.is_on_word(caret, is_big) =>
            {
                let end = text.end_of_words(caret, count, is_big);
                Some(text.span(caret, end, Motion::WordEnd { is_big }))
            }
            Target::Motion(motion) => {
                let to = self.resolve(motion, command.count, caret, window, cx)?;
                Some(text.span(caret, to, motion))
            }
        }
    }

    fn delete(&mut self, spans: &[Span], text: &Text, cx: &mut Context<Self>) {
        let mut ranges: Vec<Range<usize>> = Vec::with_capacity(spans.len());
        for span in spans {
            let range = if span.is_lines {
                with_line_break(&span.range, text)
            } else {
                span.range.clone()
            };
            match ranges.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => ranges.push(range),
            }
        }
        let is_lines = spans[0].is_lines;
        let starts: Vec<_> = spans.iter().map(|span| span.range.start).collect();
        let edits = ranges.into_iter().map(|range| (range, "".into()));
        self.edit(
            edits.collect(),
            |changes, text| {
                let starts = mapped(&starts, changes);
                if is_lines {
                    let rows = starts.into_iter().map(|start| text.row(start));
                    rows.map(|row| text.first_nonblank(row)).collect()
                } else {
                    starts
                }
            },
            cx,
        );
    }

    fn shift(
        &mut self,
        spans: &[Span],
        is_indent: bool,
        times: usize,
        text: &Text,
        cx: &mut Context<Self>,
    ) {
        let indent: Arc<str> = self.indent.repeat(times).into();
        let mut rows: Vec<_> = spans
            .iter()
            .flat_map(|span| text.row(span.range.start)..=text.row(span.range.end))
            .collect();
        rows.dedup();
        let first = rows[0];
        let edits = rows.into_iter().filter(|row| !text.is_blank(*row));
        let edits = edits.map(|row| {
            let start = text.line(row).start;
            if is_indent {
                return (start..start, indent.clone());
            }
            let before = text.indent(row);
            let removed = if before.starts_with('\t') {
                times.min(before.len())
            } else {
                indent.len().max(times).min(before.len())
            };
            (start..start + removed, "".into())
        });
        self.edit(
            edits.collect(),
            |_, text| vec![text.first_nonblank(first)],
            cx,
        );
    }

    pub(crate) fn replace_characters(
        &mut self,
        character: char,
        count: usize,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        if let Some(kind) = self.visual_kind() {
            let spans = self.visual_spans(kind, &text);
            self.leave_visual(cx);
            let start = spans[0].range.start;
            let edits = spans.iter().map(|span| {
                let old = text.snapshot.slice(span.range.clone());
                let mut replaced = String::with_capacity(old.len());
                let mut at = span.range.start;
                while at < span.range.end {
                    let next = text.next(at);
                    match text.character(at) {
                        Some('\n' | '\r') => replaced.push_str(&text.snapshot.slice(at..next)),
                        _ => replaced.push(character),
                    }
                    at = next;
                }
                (span.range.clone(), replaced.into())
            });
            return self.edit(edits.collect(), |_, _| vec![start], cx);
        }
        let mut edits = Edits::new();
        for caret in self.carets(cx) {
            let line = text.line_around(caret);
            let Some(end) = after_characters(&text, caret, count, line.end) else {
                return;
            };
            let replacement = if character == '\n' {
                self.buffer(cx).read(cx).line_ending().as_str().to_owned()
            } else {
                character.to_string().repeat(count)
            };
            edits.push((caret..end, replacement.into()));
        }
        self.edit(
            edits,
            |changes, text| {
                let ends = changes.new_ranges().map(|range| range.end);
                ends.map(|end| {
                    if character == '\n' {
                        end
                    } else {
                        text.previous(end)
                    }
                })
                .collect()
            },
            cx,
        );
    }

    pub(crate) fn toggle_case(&mut self, count: usize, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let edits = self.carets(cx).into_iter().map(|caret| {
            let line = text.line_around(caret);
            let end = after_characters(&text, caret, count, line.end).unwrap_or(line.end);
            let old = text.snapshot.slice(caret..end);
            (caret..end, with_case(&old, Operator::ToggleCase).into())
        });
        self.edit(edits.collect(), crate::ends_of_edits, cx);
    }

    pub(crate) fn join(&mut self, count: usize, has_space: bool, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let head = self.head(cx);
        let (first, last) = match self.visual_kind() {
            Some(_) => {
                let rows = [self.ends.anchor, self.ends.head].map(|end| text.row(end));
                (rows[0].min(rows[1]), rows[0].max(rows[1]))
            }
            None => (text.row(head), text.row(head) + count.max(2) - 1),
        };
        let last = last.max(first + 1).min(text.last_row());
        self.leave_visual(cx);
        let mut edits = Edits::new();
        for row in first..last {
            let (line, next) = (text.line(row), text.line(row + 1));
            let indent = if has_space {
                text.indent(row + 1).len()
            } else {
                0
            };
            let start = next.start + indent;
            let is_beside_space = line.is_empty()
                || start == next.end
                || text.snapshot.slice(line.clone()).ends_with([' ', '\t'])
                || text.character(start) == Some(')');
            let space = if has_space && !is_beside_space {
                " "
            } else {
                ""
            };
            edits.push((line.end..start, space.into()));
        }
        let Some((junction, _)) = edits.last() else {
            return;
        };
        let junction = junction.start;
        self.edit(
            edits,
            |changes, _| vec![changes.map_offset(junction, Bias::Left)],
            cx,
        );
    }

    /// Adds to the number under or after the caret in its line.
    pub(crate) fn add(&mut self, count: usize, is_negative: bool, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let caret = self.head(cx);
        self.leave_visual(cx);
        let line = text.line_around(caret);
        let source = text.snapshot.slice(line.clone());
        let is_digit = |index: usize| source.as_bytes()[index].is_ascii_digit();
        let at = caret - line.start;
        let Some(found) = (at..source.len()).find(|index| is_digit(*index)) else {
            return;
        };
        let start = (0..found).rev().take_while(|index| is_digit(*index)).last();
        let mut start = start.unwrap_or(found);
        let end = (found..source.len())
            .find(|index| !is_digit(*index))
            .unwrap_or(source.len());
        let width = end - start;
        let has_zeros = width > 1 && is_digit(start) && source[start..end].starts_with('0');
        let before = source[..start].chars().next_back();
        let two_before = source[..start].chars().rev().nth(1);
        let has_minus = before == Some('-') && !two_before.is_some_and(char::is_alphanumeric);
        start -= usize::from(has_minus);
        let Ok(number) = source[start..end].parse::<i128>() else {
            return;
        };
        let count = count as i128;
        let sum = number + if is_negative { -count } else { count };
        let new = if has_zeros {
            let sign = if sum < 0 { "-" } else { "" };
            format!("{sign}{:0width$}", sum.unsigned_abs())
        } else {
            sum.to_string()
        };
        let range = line.start + start..line.start + end;
        self.edit(
            vec![(range, new.into())],
            |changes, text| {
                let ends = changes.new_ranges().map(|range| range.end);
                ends.map(|end| text.previous(end)).collect()
            },
            cx,
        );
    }

    pub(crate) fn paste(&mut self, is_after: bool, command: &Command, cx: &mut Context<Self>) {
        let Some(register) = registers::read(command.register, cx) else {
            return;
        };
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let kind = register.kind.unwrap_or(VisualKind::Chars);
        let line_ending = self.buffer(cx).read(cx).line_ending();
        let count = command.count();
        if let Some(selected) = self.visual_kind() {
            return self.paste_over(selected, kind, &register.text.repeat(count), cx);
        }
        let carets = self.carets(cx);
        match kind {
            VisualKind::Lines => {
                let lines = vec![register.text.as_str(); count].join("\n");
                let lines = line_ending.normalize(&lines);
                let line_break = line_ending.as_str();
                let length = line_break.len();
                let edits = carets.iter().map(|caret| {
                    let row = text.row(*caret);
                    if is_after {
                        let last = self.editor.read(cx).rows_drawn_with(row).end - 1;
                        let end = text.line(last).end;
                        (end..end, format!("{line_break}{lines}").into())
                    } else {
                        let start = text.line(row).start;
                        (start..start, format!("{lines}{line_break}").into())
                    }
                });
                let skipped = if is_after { length } else { 0 };
                self.edit(
                    edits.collect(),
                    |changes, text| {
                        let starts = changes.new_ranges().map(|range| range.start + skipped);
                        starts
                            .map(|start| text.first_nonblank(text.row(start)))
                            .collect()
                    },
                    cx,
                );
            }
            VisualKind::Chars => {
                let pasted = line_ending.normalize(&register.text.repeat(count));
                let pasted: Arc<str> = pasted.into();
                let has_lines = register.text.contains('\n');
                let edits = carets.iter().map(|caret| {
                    let at = if is_after { text.after(*caret) } else { *caret };
                    (at..at, pasted.clone())
                });
                self.edit(
                    edits.collect(),
                    |changes, text| {
                        let ranges = changes.new_ranges();
                        ranges
                            .map(|range| {
                                if has_lines {
                                    range.start
                                } else {
                                    text.previous(range.end).max(range.start)
                                }
                            })
                            .collect()
                    },
                    cx,
                );
            }
            VisualKind::Block => {
                let at = if is_after {
                    text.after(carets[0])
                } else {
                    carets[0]
                };
                let (row, column) = (text.row(at), text.column(at));
                let pieces: Vec<_> = register.text.split('\n').collect();
                let width = pieces.iter().map(|piece| piece.chars().count()).max();
                let width = width.unwrap_or_default();
                let mut edits = Edits::new();
                let mut below = String::new();
                for (index, piece) in pieces.iter().enumerate() {
                    let padding = width - piece.chars().count();
                    let piece = format!("{piece}{}", " ".repeat(padding)).repeat(count);
                    if row + index > text.last_row() {
                        let lead = " ".repeat(column);
                        below.push_str(line_ending.as_str());
                        below.push_str(&format!("{lead}{}", piece.trim_end()));
                        continue;
                    }
                    let end = text.line(row + index).end;
                    let place = text.at_column(row + index, column);
                    let lead = " ".repeat(column.saturating_sub(text.column(place)));
                    let piece = if place == end {
                        format!("{lead}{}", piece.trim_end())
                    } else {
                        piece
                    };
                    edits.push((place..place, piece.into()));
                }
                if let Some((range, last)) = edits.last_mut()
                    && !below.is_empty()
                {
                    let rest = text.snapshot.slice(range.end..text.end()).into_owned();
                    *range = range.start..text.end();
                    *last = format!("{last}{rest}{below}").into();
                }
                self.edit(edits, |_, _| vec![at], cx);
            }
        }
    }

    /// Puts a register in the place of the selection, which goes into the unnamed one.
    fn paste_over(
        &mut self,
        selected: VisualKind,
        kind: VisualKind,
        pasted: &str,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let spans = self.visual_spans(selected, &text);
        self.leave_visual(cx);
        let pieces = spans
            .iter()
            .map(|span| text.snapshot.slice(span.range.clone()));
        let register = Register {
            text: pieces.collect::<Vec<_>>().join("\n").replace("\r\n", "\n"),
            kind: Some(selected),
        };
        registers::write(None, register, true, cx);
        let is_apart = kind == VisualKind::Lines && selected != VisualKind::Lines;
        let pasted = if is_apart {
            format!("\n{pasted}\n")
        } else {
            pasted.to_owned()
        };
        let line_ending = self.buffer(cx).read(cx).line_ending();
        let mut pasted = Arc::<str>::from(line_ending.normalize(&pasted));
        let start = spans[0].range.start;
        let edits = spans.into_iter().map(|span| {
            let piece = std::mem::replace(&mut pasted, "".into());
            (span.range, piece)
        });
        self.edit(edits.collect(), |_, _| vec![start], cx);
    }
}

fn mapped(offsets: &[usize], changes: &ChangeSet) -> Vec<usize> {
    let offsets = offsets.iter();
    offsets
        .map(|offset| changes.map_offset(*offset, Bias::Left))
        .collect()
}

/// Whole lines with the break after them, or with the one before them at the end of the text.
fn with_line_break(range: &Range<usize>, text: &Text) -> Range<usize> {
    if range.end < text.end() {
        range.start..text.next(range.end)
    } else if range.start > text.start {
        text.previous(range.start)..range.end
    } else {
        range.clone()
    }
}

fn after_characters(text: &Text, from: usize, count: usize, line_end: usize) -> Option<usize> {
    let mut at = from;
    for _ in 0..count {
        if at >= line_end {
            return None;
        }
        at = text.next(at);
    }
    Some(at)
}

fn with_case(text: &str, operator: Operator) -> String {
    match operator {
        Operator::Lowercase => text.to_lowercase(),
        Operator::Uppercase => text.to_uppercase(),
        _ => text
            .chars()
            .flat_map(|character| {
                let is_upper = character.is_uppercase();
                let lower = is_upper.then(|| character.to_lowercase());
                let upper = (!is_upper).then(|| character.to_uppercase());
                lower
                    .into_iter()
                    .flatten()
                    .chain(upper.into_iter().flatten())
            })
            .collect(),
    }
}
