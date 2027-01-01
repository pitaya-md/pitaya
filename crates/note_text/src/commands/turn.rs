//! Commands that turn whole lines into items, quotes or plain text.

use super::{
    Answer, Note,
    lines::LineKind,
    note::{Edits, follow},
    place::{Container, Level, Place, columns},
};
use markdown::{BlockKind, ListKind};
use rustc_hash::FxHashSet;
use std::ops::Range;
use text::{Selection, Selections};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListForm {
    Bulleted,
    Numbered,
}

impl ListForm {
    fn fits(self, marker: &str) -> bool {
        let is_number = marker.starts_with(|first: char| first.is_ascii_digit());
        is_number == (self == Self::Numbered)
    }

    /// The marker of the item after one marked `marker`.
    fn after(marker: &str) -> String {
        let digits = marker.trim_end_matches(['.', ')']);
        match digits.parse::<u32>() {
            Ok(number) => format!("{}{}", number.saturating_add(1), &marker[digits.len()..]),
            Err(_) => marker.to_owned(),
        }
    }
}

/// Makes items of a list out of the selected lines, or text again when all of them are such items.
pub fn toggle_list(mut note: Note, selections: &Selections, form: ListForm) -> Answer {
    if note.are_items(&note.selected_lines(selections), form) {
        let edits = note.without_items(&note.selected_lines(selections));
        return apply(note, selections, edits);
    }
    let mut selections = selections.clone();
    // An item takes what is in it along, so that items in each other have to change one by one.
    for depth in 0.. {
        let (edits, deepest) = note.list_edits(&note.selected_lines(&selections), form, depth);
        let changes = note.edit(edits)?;
        selections = follow(&selections, &changes);
        if depth >= deepest {
            break;
        }
    }
    note.finish(selections)
}

/// Quotes the selected lines, or takes the innermost quote around them away when all have one.
pub fn toggle_quote(note: Note, selections: &Selections) -> Answer {
    let lines = note.quotable_lines(selections);
    let mut texts = lines.iter().filter(|line| !note.is_blank(line)).peekable();
    let is_on = if texts.peek().is_none() {
        lines
            .iter()
            .any(|line| note.quote_marker_on(line).is_some())
    } else {
        texts.all(|line| note.quote_marker_on(line).is_some())
    };
    let edits = if is_on {
        note.without_quotes(&lines)
    } else {
        note.quote_edits(&lines)
    };
    apply(note, selections, edits)
}

/// Makes plain text of the selected headings and items, or else of the selected quotes.
pub fn turn_into_text(note: Note, selections: &Selections) -> Answer {
    let selected = note.selected_lines(selections);
    let mut edits = note.without_items(&selected);
    for line in &selected {
        if let LineKind::Heading { markers, .. } = note.line_kind(line) {
            markers.remove(&note, &mut edits);
        }
    }
    if edits.is_empty() {
        edits = note.without_quotes(&selected);
    }
    apply(note, selections, edits)
}

fn apply(mut note: Note, selections: &Selections, edits: Edits) -> Answer {
    let changes = note.edit(edits)?;
    note.finish(follow(selections, &changes))
}

/// The markers that the lines above a line have, by their columns.
#[derive(Default)]
struct MarkersAbove(Vec<(usize, String)>);

impl MarkersAbove {
    /// The marker of the next item at a column. `current` is what the item has now.
    fn next(
        &mut self,
        note: &Note,
        line: &Range<usize>,
        column: usize,
        current: Option<&str>,
        form: ListForm,
    ) -> String {
        while self.0.last().is_some_and(|(last, _)| *last > column) {
            self.0.pop();
        }
        if let Some((last, marker)) = self.0.last_mut()
            && *last == column
        {
            *marker = ListForm::after(marker);
            return marker.clone();
        }
        let current = current.filter(|marker| form.fits(marker));
        let marker = current.map(str::to_owned).or_else(|| {
            let above = note.marker_above(line, column)?;
            form.fits(&above).then(|| ListForm::after(&above))
        });
        let marker = marker.unwrap_or_else(|| match form {
            ListForm::Bulleted => "-".to_owned(),
            ListForm::Numbered => "1.".to_owned(),
        });
        self.0.push((column, marker.clone()));
        marker
    }
}

impl Note {
    /// The index of the innermost item, when its marker is on a line.
    fn item_index_on(&self, place: &Place, line: &Range<usize>) -> Option<usize> {
        let index = place.innermost_item()?;
        let marker = place.levels[index].marker();
        (line.start <= marker.start && marker.end <= line.end).then_some(index)
    }

    fn line_above(&self, line: &Range<usize>) -> Option<Range<usize>> {
        let row = self.text().row_at(line.start).checked_sub(1)?;
        Some(self.text().line_range(row))
    }

    fn line_below(&self, line: &Range<usize>) -> Option<Range<usize>> {
        let row = self.text().row_at(line.start) + 1;
        (row < self.text().line_count()).then(|| self.text().line_range(row))
    }

    pub(super) fn is_blank(&self, line: &Range<usize>) -> bool {
        matches!(self.line_kind(line), LineKind::Blank(_))
    }

    fn column(&self, line: &Range<usize>, offset: usize) -> usize {
        columns(0, &self.source()[line.start..offset])
    }

    fn marker_above(&self, line: &Range<usize>, column: usize) -> Option<String> {
        let above = self.line_above(line)?;
        let place = self.place(above.start);
        let marker = place.levels.iter().rev().find_map(|level| {
            let marker = level.marker();
            let own_line = self.line(marker.start);
            (level.is_item() && self.column(&own_line, marker.start) == column).then_some(marker)
        })?;
        Some(self.source()[marker].to_owned())
    }

    /// Whether the lines have items of a list of this form, and nothing else.
    fn are_items(&self, lines: &[Range<usize>], form: ListForm) -> bool {
        let mut markers = FxHashSet::default();
        let is_right = lines.iter().all(|line| {
            let place = self.place(line.start);
            let Some(index) = self.item_index_on(&place, line) else {
                return is_in(&place, &markers) || self.is_blank(line);
            };
            let Container::Item { item, list, .. } = place.levels[index].container else {
                return false;
            };
            markers.insert(place.levels[index].marker().start);
            let is_bulleted = list.kind == ListKind::Bullet;
            item.task.is_none() && is_bulleted == (form == ListForm::Bulleted)
        });
        is_right && !markers.is_empty()
    }

    /// What makes items out of the lines that are in `depth` containers, and the most containers
    /// that a line is in.
    fn list_edits(&self, lines: &[Range<usize>], form: ListForm, depth: usize) -> (Edits, usize) {
        let mut edits = Edits::new();
        let mut deepest = 0;
        let mut above = MarkersAbove::default();
        let mut markers = FxHashSet::default();
        let mut blank = None;
        let mut has_text = false;
        for line in lines {
            let place = self.place(line.start);
            if let Some(index) = self.item_index_on(&place, line) {
                has_text = true;
                deepest = deepest.max(index);
                let level = place.levels[index];
                let marker = level.marker();
                markers.insert(marker.start);
                let column = self.column(line, marker.start);
                let current = &self.source()[marker];
                let new = above.next(self, line, column, Some(current), form);
                if index != depth {
                    continue;
                }
                let levels = &place.levels[..=index];
                self.rewrite_item(levels, &self.prefix(levels), &new, &mut edits);
                if let Container::Item { item, .. } = level.container
                    && let Some(task) = item.task
                {
                    let task = level.resolve(task.span);
                    edits.push((task.start..self.text_start(&level), String::new()));
                }
                continue;
            }
            if is_in(&place, &markers) {
                continue;
            }
            let kind = self.line_kind(line);
            let start = match &kind {
                LineKind::Text(start) | LineKind::Heading { start, .. } => *start,
                LineKind::Blank(start) => {
                    blank.get_or_insert((line.clone(), *start));
                    continue;
                }
                LineKind::Other => continue,
            };
            has_text = true;
            let own_depth = place.levels.len();
            deepest = deepest.max(own_depth);
            // A heading can start above this line, and is one text whichever of its lines are selected.
            let line = &self.line(start);
            if edits.last().is_some_and(|(last, _)| last.end >= start) {
                continue;
            }
            let new = above.next(self, line, self.column(line, start), None, form);
            if own_depth != depth {
                continue;
            }
            edits.push((start..start, new + " "));
            if let LineKind::Heading { markers, .. } = kind {
                markers.remove(self, &mut edits);
            }
        }
        if let Some((line, start)) = blank.filter(|_| !has_text) {
            let new = above.next(self, &line, self.column(&line, start), None, form);
            edits.push((start..start, new + " "));
        }
        (edits, deepest)
    }

    /// Takes the markers of the items on the lines away. Blank lines keep the text apart from the
    /// lists around it.
    fn without_items(&self, lines: &[Range<usize>]) -> Edits {
        let selected: FxHashSet<_> = lines.iter().map(|line| line.start).collect();
        let is_other =
            |line: &Range<usize>| !selected.contains(&line.start) && !self.is_blank(line);
        let mut edits = Edits::new();
        for line in lines {
            let place = self.place(line.start);
            let Some(index) = self.item_index_on(&place, line) else {
                continue;
            };
            let level = place.levels[index];
            let break_line = self.blank_line(&place.levels[..index]);
            let is_below_item = self.line_above(line).filter(is_other).is_some_and(|above| {
                let place = self.place(above.start);
                place.innermost_item().is_some()
            });
            let mut before = self.source()[line.start..level.marker().start].to_owned();
            if is_below_item {
                before.insert_str(0, &break_line);
            }
            self.replace(line.start..self.text_start(&level), &before, &mut edits);
            let below = self.line_below(line).filter(is_other);
            let next_item = below.filter(|below| {
                let place = self.place(below.start);
                self.item_index_on(&place, below).is_some()
            });
            edits.extend(next_item.map(|below| (below.start..below.start, break_line)));
        }
        edits
    }

    /// A line that is only in the containers of `levels`, with its break.
    pub(super) fn blank_line(&self, levels: &[Level]) -> String {
        self.content_prefix(levels).trim_end().to_owned() + self.line_break()
    }

    fn quote_marker_on(&self, line: &Range<usize>) -> Option<(usize, Range<usize>)> {
        let place = self.place(line.start);
        place
            .levels
            .iter()
            .enumerate()
            .rev()
            .find_map(|(index, level)| {
                let Container::Quote(quote) = level.container else {
                    return None;
                };
                let markers = quote.markers.iter().map(|marker| level.resolve(*marker));
                let mut here =
                    markers.filter(|marker| line.start <= marker.start && marker.end <= line.end);
                Some((index, here.next()?))
            })
    }

    /// The selected lines, with all lines of a block that cannot be cut in two.
    fn quotable_lines(&self, selections: &Selections) -> Vec<Range<usize>> {
        let mut lines = Vec::new();
        for line in self.selected_lines(selections) {
            let place = self.place(line.start);
            if place.is_verbatim()
                && let Some((section, block)) = place.leaf
            {
                let block = section.resolve(block.span);
                lines.extend(self.lines(Selection::new(block.start, block.end)));
            } else {
                lines.push(line);
            }
        }
        let frontmatter = self.document().frontmatter();
        let start = frontmatter.map_or(0, |frontmatter| frontmatter.range().end);
        lines.retain(|line| start <= line.start);
        lines.sort_by_key(|line| line.start);
        lines.dedup();
        lines
    }

    fn quote_edits(&self, lines: &[Range<usize>]) -> Edits {
        let is_text = |line: &Range<usize>| !self.is_blank(line);
        let first = lines.iter().position(is_text).unwrap_or(0);
        let last = lines.iter().rposition(is_text).unwrap_or(0);
        let Some((top, bottom)) = lines.get(first).zip(lines.get(last)) else {
            return Edits::new();
        };
        let place = self.place(top.start);
        let outside = place.levels.iter().take_while(|level| {
            let is_here = level.marker().start >= top.start;
            !(level.is_item() && is_here)
        });
        let outside = &place.levels[..outside.count()];
        let prefix = self.content_prefix(outside);
        let mut edits = Edits::new();
        for line in &lines[first..=last] {
            let text = &self.source()[line.clone()];
            let same = prefix.bytes().zip(text.bytes());
            let start = line.start + same.take_while(|(prefix, text)| prefix == text).count();
            let marker = if first != last && self.is_blank(line) {
                ">"
            } else {
                "> "
            };
            edits.push((start..start, marker.to_owned()));
        }
        let goes_on = self.line_below(bottom).filter(|below| {
            let place = self.place(below.start);
            place.leaf.is_some_and(|(section, block)| {
                matches!(block.kind, BlockKind::Paragraph(_))
                    && section.resolve(block.span).start < below.start
            })
        });
        edits.extend(goes_on.map(|below| (below.start..below.start, self.blank_line(outside))));
        edits
    }

    fn without_quotes(&self, lines: &[Range<usize>]) -> Edits {
        let selected: FxHashSet<_> = lines.iter().map(|line| line.start).collect();
        let mut edits = Edits::new();
        for line in lines {
            let Some((index, marker)) = self.quote_marker_on(line) else {
                continue;
            };
            let is_below_quote = self
                .line_above(line)
                .filter(|above| !selected.contains(&above.start))
                .and_then(|above| self.quote_marker_on(&above))
                .is_some_and(|(above, _)| above >= index);
            let mut before = self.source()[line.start..marker.start].to_owned();
            if is_below_quote {
                let place = self.place(line.start);
                before.insert_str(0, &self.blank_line(&place.levels[..index]));
            }
            self.replace(line.start..marker.end, &before, &mut edits);
        }
        edits
    }
}

/// Whether the innermost item is one of those with `markers`.
fn is_in(place: &Place, markers: &FxHashSet<usize>) -> bool {
    let item = place.innermost_item().map(|index| place.levels[index]);
    item.is_some_and(|item| markers.contains(&item.marker().start))
}
