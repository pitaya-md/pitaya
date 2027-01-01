//! Commands that put something new into a note.

use super::{
    Answer, Note, TextStyle,
    lines::LineKind,
    note::{Edits, moved},
    tables::to_cell,
    toggle_style,
};
use markdown::BlockKind;
use std::ops::Range;
use text::{Selection, Selections};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewBlock {
    Code,
    Math,
    /// A callout of a type.
    Callout(&'static str),
    Table,
}

/// The lines of a new block, and what is selected in one of them.
struct Lines {
    lines: Vec<String>,
    selected: (usize, Range<usize>),
}

impl NewBlock {
    /// The block with the lines of `text` in it.
    fn lines(self, text: &[&str]) -> Lines {
        let fenced = |fence: &str| {
            let mut lines = vec![fence.to_owned()];
            lines.extend(text.iter().map(|line| (*line).to_owned()));
            lines.push(fence.to_owned());
            lines
        };
        let lines = match self {
            Self::Code => {
                let longest = text.iter().map(|line| {
                    let line = line.trim_start();
                    line.len() - line.trim_start_matches('`').len()
                });
                fenced(&"`".repeat((longest.max().unwrap_or(0) + 1).max(3)))
            }
            Self::Math => fenced("$$"),
            Self::Callout(kind) => {
                let quoted = text.iter().map(|line| format!("> {line}"));
                std::iter::once(format!("> [!{kind}]"))
                    .chain(quoted)
                    .collect()
            }
            Self::Table => return table(text),
        };
        let last = text.len();
        let end = lines[last].len();
        Lines {
            lines,
            selected: (last, end..end),
        }
    }
}

/// A table with the cells that tabs or commas separate in `text`, or an empty one.
fn table(text: &[&str]) -> Lines {
    let split = |separator: char| -> Option<Vec<Vec<&str>>> {
        let rows: Vec<Vec<_>> = text
            .iter()
            .map(|line| line.split(separator).map(str::trim).collect())
            .collect();
        let width = rows.first()?.len();
        (width > 1 && rows.iter().all(|row| row.len() == width)).then_some(rows)
    };
    let found = split('\t').or_else(|| split(','));
    let rows = found.unwrap_or_else(|| vec![vec![""; 2]; 2]);
    let rows = rows.iter().map(|row| row.iter().map(|cell| to_cell(cell)));
    table_of(&rows.map(Iterator::collect).collect::<Vec<_>>())
}

/// A table with these cells, of which the first row is the header.
fn table_of(rows: &[Vec<String>]) -> Lines {
    let mut lines: Vec<_> = rows
        .iter()
        .map(|row| format!("| {} |", row.join(" | ")))
        .collect();
    lines.insert(1, format!("| {} |", vec!["---"; rows[0].len()].join(" | ")));
    Lines {
        lines,
        selected: (0, 2..2),
    }
}

/// Puts a block in the place of the selected lines, with their text in it, or below the text that
/// the caret is in.
pub fn insert_block(note: Note, selections: &Selections, block: NewBlock) -> Answer {
    insert(note, selections, block == NewBlock::Table, |text| {
        block.lines(text)
    })
}

/// Puts a table with these cells in the place of the selected lines. There is at least one row.
pub(super) fn insert_table(note: Note, selections: &Selections, rows: &[Vec<String>]) -> Answer {
    insert(note, selections, false, |_| table_of(rows))
}

fn insert(
    mut note: Note,
    selections: &Selections,
    stays_below_text: bool,
    new_lines: impl Fn(&[&str]) -> Lines,
) -> Answer {
    let selection = selections.primary();
    if note.is_verbatim_at(selection.head) || note.is_verbatim_at(selection.anchor) {
        return note.finish(selections.clone());
    }
    let selected: Vec<_> = note.lines(selection).collect();
    let (Some(first), Some(last)) = (selected.first(), selected.last()) else {
        return note.finish(selections.clone());
    };
    let place = note.place(first.start);
    let prefix = note.content_prefix(&place.levels);
    let blank = note.blank_line(&place.levels);
    let line_break = note.line_break();
    let has_text = !selection.is_caret() || note.is_blank(first);
    let is_empty_table = stays_below_text
        && has_text
        && !note.is_blank(first)
        && !note.source()[selection.range()].contains(['\t', ',']);
    let cut_table = cut_table_end(&note, selection);
    let is_below = !has_text || is_empty_table || cut_table.is_some();

    let (range, new, before) = if is_below {
        let end = place
            .leaf
            .map_or(last.end, |(section, block)| section.resolve(block.span).end);
        let end = note.line(end.max(last.end).max(cut_table.unwrap_or(0))).end;
        let before = format!("{line_break}{blank}{prefix}");
        (end..end, new_lines(&[""]), before)
    } else {
        let start = note.line_text_start(&place, first);
        let texts: Vec<_> = selected
            .iter()
            .enumerate()
            .map(|(index, line)| {
                let text = &note.source()[line.clone()];
                match index {
                    0 => &note.source()[start..line.end],
                    _ => text.strip_prefix(&prefix).unwrap_or(text.trim_start()),
                }
            })
            .collect();
        let is_first_on_line = place
            .levels
            .iter()
            .any(|level| level.is_item() && level.marker().start >= first.start);
        let row = note.text().row_at(first.start);
        let follows_text =
            !is_first_on_line && row > 0 && !note.is_blank(&note.text().line_range(row - 1));
        let before = if follows_text {
            let line_start = &note.source()[first.start..start];
            format!("{}{line_break}{line_start}", blank.trim_end())
        } else {
            String::new()
        };
        (start..last.end, new_lines(&texts), before)
    };
    let range = if before.is_empty() || is_below {
        range
    } else {
        first.start..range.end
    };

    let mut text = before;
    let mut caret = 0..0;
    for (index, line) in new.lines.iter().enumerate() {
        if index > 0 {
            text.push_str(line_break);
            text.push_str(if line.is_empty() {
                prefix.trim_end()
            } else {
                &prefix
            });
        }
        if index == new.selected.0 {
            if line.is_empty() && index > 0 {
                text.truncate(text.len() - prefix.trim_end().len());
                text.push_str(&prefix);
            }
            caret = text.len() + new.selected.1.start..text.len() + new.selected.1.end;
        }
        text.push_str(line);
    }
    let row = note.text().row_at(range.end) + 1;
    if row < note.text().line_count() && !note.is_blank(&note.text().line_range(row)) {
        text.push_str(line_break);
        text.push_str(blank.trim_end());
    }
    let start = range.start;
    note.edit(vec![(range, text)])?;
    note.finish(Selection::new(start + caret.start, start + caret.end).into())
}

/// What a fence has before its last character is typed.
const ALMOST_FENCE: &str = "``";

/// Types the last character of a fence, and closes the block that it opens. `None` where it opens none.
pub fn open_fence(mut note: Note, caret: usize) -> Answer {
    let line = note.line(caret);
    let place = note.place(caret);
    let start = note.line_text_start(&place, &line);
    if place.is_verbatim()
        || caret != line.end
        || start > caret
        || note.source()[start..caret] != *ALMOST_FENCE
    {
        return Ok(None);
    }
    let prefix = note.content_prefix(&place.levels);
    let text = format!("`{}{prefix}{ALMOST_FENCE}`", note.line_break());
    note.edit(vec![(caret..caret, text)])?;
    note.finish(Selection::caret(caret + 1).into())
}

/// Deletes the last character of a fence together with the one that closes it, when nothing is in the
/// block. `None` for any other character.
pub fn delete_fence(mut note: Note, caret: usize) -> Answer {
    let place = note.place(caret);
    let Some((section, block)) = place.leaf else {
        return Ok(None);
    };
    let BlockKind::Code(code) = &block.kind else {
        return Ok(None);
    };
    let Some(closing) = code.fence.and_then(|fence| fence.closing) else {
        return Ok(None);
    };
    let (range, closing) = (section.resolve(block.span), section.resolve(closing));
    let is_empty = code.lines.is_empty() && note.line(caret).end == caret;
    if !is_empty || note.source()[range.start..caret] != *"```" || closing.end != range.end {
        return Ok(None);
    }
    note.edit(vec![(caret - 1..range.end, String::new())])?;
    note.finish(Selection::caret(caret - 1).into())
}

/// The end of the table that the selection starts or ends in without having all of it. Its rows
/// cannot go into another block.
fn cut_table_end(note: &Note, selection: Selection) -> Option<usize> {
    let selected = selection.range();
    let ends = [selected.start, selected.end].into_iter();
    let tables = ends.filter_map(|offset| {
        let (section, block) = note.place(offset).leaf?;
        let is_table = matches!(block.kind, BlockKind::Table(_));
        is_table.then(|| section.resolve(block.span))
    });
    let cut = tables.filter(|table| {
        let end = table.start + note.source()[table.clone()].trim_end().len();
        selected.start > table.start || selected.end < end
    });
    cut.map(|table| table.end).max()
}

/// Makes the selected text a formula, or text again. Several lines become a block.
pub fn toggle_math(note: Note, selections: &Selections) -> Answer {
    let primary = selections.primary();
    if note.lines(primary).count() > 1 {
        return insert_block(note, selections, NewBlock::Math);
    }
    toggle_style(note, selections, TextStyle::Math)
}

/// Puts a picture at every selection, described by the selected text, with the caret where its
/// address goes.
pub fn insert_image(mut note: Note, selections: &Selections) -> Answer {
    let mut edits = Edits::new();
    for selection in selections.iter() {
        let range = selection.range();
        if note.is_verbatim_at(range.start) || note.is_verbatim_at(range.end) {
            return note.finish(selections.clone());
        }
        let start = note.after_line_markers(range.start);
        let range = start..range.end.max(start);
        let text = note.source()[range.clone()].replace(['\r', '\n'], " ");
        edits.push((range, format!("![{text}]()")));
    }
    let ends: Vec<_> = edits.iter().map(|(range, _)| range.end).collect();
    let changes = note.edit(edits)?;
    let carets = selections.transform(|selection| {
        let end = ends
            .iter()
            .copied()
            .find(|end| *end >= selection.range().end);
        let end = Selection::caret(end.unwrap_or(selection.head));
        Selection::caret(moved(end, &changes).head - 1)
    });
    note.finish(carets)
}

impl Note {
    fn line_text_start(&self, place: &super::place::Place, line: &Range<usize>) -> usize {
        match self.line_kind(line) {
            LineKind::Text(start) | LineKind::Blank(start) | LineKind::Heading { start, .. } => {
                start
            }
            LineKind::Other => self.text_start_on(place, line),
        }
    }
}
