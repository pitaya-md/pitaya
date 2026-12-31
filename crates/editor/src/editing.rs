use crate::{
    change::{Bias, ChangeSet},
    history::EditKind,
    motion::Motion,
    selection::Selection,
    view::{Editor, carets_after, report},
};
use gpui::{ClipboardEntry, ClipboardItem, Context, Window};
use std::{ops::Range, sync::Arc};

impl Editor {
    /// In the cell of a table this selects the text of the cell, and the whole text after that.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        let all = self
            .cell_to_select()
            .unwrap_or(self.display.start..self.display.text.len());
        let all = Selection::new(all.start, all.end);
        self.set_selections_without_scrolling(all.into(), cx);
    }

    /// Drops all carets but the primary one, or collapses the only selection.
    pub(crate) fn keep_primary_selection(&mut self, cx: &mut Context<Self>) {
        if self.cancel_table_drag(cx) {
            return;
        }
        let primary = self.selections.primary();
        let kept = if self.selections.len() > 1 {
            primary
        } else {
            Selection::caret(primary.head).with_affinity(primary.affinity)
        };
        self.set_selections(kept, cx);
    }

    /// Deletes the selected text, and for each caret the text up to where `motion` leads.
    pub(crate) fn delete(&mut self, motion: Motion, window: &Window, cx: &mut Context<Self>) {
        self.sync(cx);
        let ranges = self
            .selections
            .iter()
            .map(|selection| {
                if selection.is_caret() {
                    let pair = (motion == Motion::Left)
                        .then(|| self.empty_pair_around(selection.head, cx))
                        .flatten();
                    let range =
                        pair.unwrap_or_else(|| self.deletion_range(selection, motion, window));
                    self.display.keep_in_cell(selection.head, range)
                } else {
                    selection.range()
                }
            })
            .collect::<Vec<_>>();
        let carets = self.selections.iter().zip(&ranges);
        let reached = carets.filter(|(selection, _)| selection.is_caret());
        let reached = reached.map(|(_, range)| range.clone()).collect::<Vec<_>>();
        if self.open_folds_in(&reached, cx) {
            return;
        }
        self.delete_ranges(ranges, cx);
        window.notify_text_input_changed(&self.focus_handle);
    }

    fn deletion_range(&self, caret: Selection, motion: Motion, window: &Window) -> Range<usize> {
        let offset = caret.head;
        let unit = match motion {
            Motion::Left => self.display.unit_before(offset),
            Motion::Right => self.display.unit_after(offset),
            _ => {
                let end = self.moved(caret, motion, window).head;
                let range = offset.min(end)..offset.max(end);
                if range.is_empty() && motion == Motion::RowEnd {
                    self.display.unit_after(offset)
                } else if range.is_empty() && motion == Motion::RowStart {
                    self.display.unit_before(offset)
                } else {
                    Some(range)
                }
            }
        };
        unit.unwrap_or(offset..offset)
    }

    fn delete_ranges(&mut self, ranges: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let mut deleted_to = 0;
        let edits = ranges
            .into_iter()
            .map(|range| {
                let start = range.start.max(deleted_to);
                deleted_to = range.end.max(start);
                (start..deleted_to, Arc::from(""))
            })
            .collect::<Vec<_>>();
        let selections = self.selections.clone();
        report(self.transact(edits, EditKind::Deleting, carets_after(selections), cx));
    }

    /// Copies the selected text, or the lines with carets when nothing is selected. A caret in a
    /// single line copies nothing.
    pub(crate) fn copy(&mut self, cx: &mut Context<Self>) {
        let (ranges, whole_lines) = self.copied_ranges();
        if ranges.is_empty() {
            return;
        }
        let texts = ranges
            .into_iter()
            .map(|range| {
                let mut text = if self.is_reading {
                    self.display.visible_text(range)
                } else {
                    self.display.text.slice(range).into_owned()
                };
                if whole_lines && !text.ends_with('\n') {
                    text.push_str(self.buffer().read(cx).line_ending().as_str());
                }
                text
            })
            .collect::<Vec<_>>();
        cx.write_to_clipboard(CopiedText { texts, whole_lines }.into_clipboard_item());
    }

    pub(crate) fn cut(&mut self, cx: &mut Context<Self>) {
        self.copy(cx);
        if self.accepts_typing() {
            let (ranges, _) = self.copied_ranges();
            self.delete_ranges(ranges, cx);
        }
    }

    /// The lines that each selection touches, with those that are folded into them. Selections that
    /// share a line are together.
    fn selected_lines(&self) -> Vec<Range<usize>> {
        let text = &self.display.text;
        let line = |offset: usize| {
            let row = text.row_at(offset);
            let drawn = self.display.line_at(row);
            // The first row of a table is drawn together with the line below it.
            match self.display.table_row(drawn.rows.start) {
                Some(row) => row.line,
                None => drawn.range,
            }
        };
        let mut lines = Vec::<Range<usize>>::new();
        for selection in self.selections.iter() {
            let selected = selection.range();
            let (start, end) = (line(selected.start).start, line(selected.end).end);
            match lines.last_mut() {
                Some(last) if start <= last.end => last.end = last.end.max(end),
                _ => lines.push(start..end),
            }
        }
        lines
    }

    /// Copies the text of the lines with carets or selected text.
    pub(crate) fn copy_lines(&mut self, cx: &mut Context<Self>) {
        self.sync(cx);
        let lines = self.selected_lines().into_iter().map(|line| {
            if self.is_reading {
                self.display.visible_text(line)
            } else {
                self.display.text.slice(line).into_owned()
            }
        });
        let line_break = self.buffer().read(cx).line_ending().as_str();
        let text = lines.collect::<Vec<_>>().join(line_break);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    /// Puts a copy of the lines with carets or selected text below them, and selects the same in
    /// the copy.
    pub(crate) fn duplicate_lines(&mut self, cx: &mut Context<Self>) {
        if !self.accepts_typing() {
            return;
        }
        self.finish_composition(cx);
        self.sync(cx);
        let lines = self.selected_lines();
        let line_break = self.buffer().read(cx).line_ending().as_str();
        let text = &self.display.text;
        let copies = lines.iter().map(|line| {
            let copy = format!("{line_break}{}", text.slice(line.clone()));
            (line.end..line.end, Arc::from(copy))
        });
        let copies = ChangeSet::new(text, copies.collect::<Vec<_>>());
        let changes = copies.and_then(|changes| self.fit_changes(&changes, cx));
        let changes = match changes {
            Ok(changes) => changes,
            Err(error) => return report(Err(error)),
        };
        let places = changes.new_ranges().map(|range| range.start);
        let places = lines.into_iter().zip(places).collect::<Vec<_>>();
        let selections = self.selections.clone().transform(|selection| {
            let start = selection.range().start;
            let place = places.iter().rfind(|(line, _)| line.start <= start);
            let Some((line, place)) = place else {
                return selection;
            };
            let moved = |offset: usize| offset - line.start + place + line_break.len();
            Selection::new(moved(selection.anchor), moved(selection.head))
        });
        report(self.apply(changes, selections, cx));
    }

    fn copied_ranges(&self) -> (Vec<Range<usize>>, bool) {
        let whole_lines = self.selections.iter().all(|selection| selection.is_caret());
        if !whole_lines {
            let selected = self.selections.iter().map(|selection| selection.range());
            return (selected.filter(|range| !range.is_empty()).collect(), false);
        }
        if self.is_single_line() || self.is_reading {
            return (Vec::new(), false);
        }
        let text = &self.display.text;
        let mut ranges = self
            .selections
            .iter()
            .map(|caret| {
                let line = self.display.line_at(text.row_at(caret.head));
                let end = if line.rows.end < text.line_count() {
                    text.line_start(line.rows.end)
                } else {
                    line.range.end
                };
                line.range.start..end
            })
            .collect::<Vec<_>>();
        ranges.dedup();
        (ranges, true)
    }

    pub(crate) fn paste_plain(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        let paths = item.entries().iter().filter_map(|entry| match entry {
            ClipboardEntry::ExternalPaths(paths) => Some(paths.paths()),
            _ => None,
        });
        // The text beside them has only their names.
        let paths: Vec<_> = paths
            .flatten()
            .map(|path| path.display().to_string())
            .collect();
        let text = match paths.is_empty() {
            true => item.text(),
            false => Some(paths.join("\n")),
        };
        if let Some(text) = text {
            self.paste_item(&ClipboardItem::new_string(text), cx);
        }
    }

    /// Pastes text. Text copied from several selections goes back into as many carets, and copied
    /// whole lines go above the line with the caret.
    pub(crate) fn paste_item(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        let Some(copied) = CopiedText::from_clipboard_item(item) else {
            return;
        };
        self.sync(cx);
        let selections = self.selections.clone();
        let above_lines = copied.whole_lines
            && !self.is_single_line()
            && !self.is_in_cell()
            && selections.iter().all(|selection| selection.is_caret());
        let joined: Arc<str> = self.with_own_line_breaks(&copied.joined(), cx).into();
        let one_each = copied.texts.len() == selections.len();
        let edits = selections
            .iter()
            .enumerate()
            .map(|(index, selection)| {
                let text = if one_each {
                    self.with_own_line_breaks(&copied.texts[index], cx).into()
                } else {
                    joined.clone()
                };
                (selection.range(), text)
            })
            .collect::<Vec<(Range<usize>, Arc<str>)>>();
        if !above_lines {
            report(self.transact(edits, EditKind::Other, carets_after(selections), cx));
            return;
        }
        let text = &self.display.text;
        let mut edits = edits
            .into_iter()
            .map(|(caret, inserted)| {
                let line = self.display.line_at(text.row_at(caret.start));
                (line.range.start..line.range.start, inserted)
            })
            .collect::<Vec<_>>();
        edits.dedup_by_key(|(range, _)| range.start);
        let after = move |changes: &crate::ChangeSet| {
            selections
                .transform(|caret| Selection::caret(changes.map_offset(caret.head, Bias::Right)))
        };
        report(self.transact(edits, EditKind::Other, after, cx));
    }
}

/// What a copy puts on the clipboard: one text per selection.
struct CopiedText {
    texts: Vec<String>,
    whole_lines: bool,
}

const WHOLE_LINES: &str = "lines";
const RANGES: &str = "ranges";

impl CopiedText {
    fn separator(whole_lines: bool) -> &'static str {
        if whole_lines { "" } else { "\n" }
    }

    fn joined(&self) -> String {
        self.texts.join(Self::separator(self.whole_lines))
    }

    fn into_clipboard_item(self) -> ClipboardItem {
        let kind = if self.whole_lines {
            WHOLE_LINES
        } else {
            RANGES
        };
        let lengths = self.texts.iter().map(|text| text.len().to_string());
        let metadata = std::iter::once(kind.to_string())
            .chain(lengths)
            .collect::<Vec<_>>()
            .join(" ");
        ClipboardItem::new_string_with_metadata(self.joined(), metadata)
    }

    fn from_clipboard_item(item: &ClipboardItem) -> Option<Self> {
        let text = item.text()?;
        let parts = item
            .metadata()
            .and_then(|metadata| Self::split(&text, metadata));
        Some(parts.unwrap_or_else(|| Self {
            texts: vec![text],
            whole_lines: false,
        }))
    }

    /// `None` when the metadata is not ours or does not fit the text.
    fn split(text: &str, metadata: &str) -> Option<Self> {
        let mut fields = metadata.split(' ');
        let whole_lines = match fields.next()? {
            WHOLE_LINES => true,
            RANGES => false,
            _ => return None,
        };
        let separator = Self::separator(whole_lines);
        let mut texts = Vec::new();
        let mut rest = text;
        for (index, length) in fields.enumerate() {
            if index > 0 {
                rest = rest.strip_prefix(separator)?;
            }
            let (part, remaining) = rest.split_at_checked(length.parse().ok()?)?;
            texts.push(part.to_string());
            rest = remaining;
        }
        (rest.is_empty() && !texts.is_empty()).then_some(Self { texts, whole_lines })
    }
}
