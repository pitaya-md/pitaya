use super::{
    Answer, Note,
    note::{Edits, follow},
    place::{Container, Place, blanks},
};
use editor::Selections;
use markdown::{BlockKind, Date, HeadingMarkers};
use std::ops::Range;

const OPEN: &str = "[ ] ";

/// What a line is to the commands that change whole lines.
pub(super) enum LineKind {
    /// Text that can become a heading or a task. It starts at the offset.
    Text(usize),
    /// Nothing but the markers of the containers around it, up to the offset.
    Blank(usize),
    Heading {
        level: u8,
        start: usize,
        markers: Markers,
    },
    /// Code, a table and other text where the commands do nothing.
    Other,
}

pub(super) enum Markers {
    Atx {
        opening: Range<usize>,
        closing: Option<Range<usize>>,
    },
    /// The underline, with the line break before it.
    Setext(Range<usize>),
}

impl Markers {
    pub fn remove(self, note: &Note, edits: &mut Edits) {
        match self {
            Self::Setext(underline) => edits.push((underline, String::new())),
            Self::Atx { opening, closing } => {
                let rest = &note.source()[opening.end..note.line(opening.end).end];
                edits.push((opening.start..opening.end + blanks(rest), String::new()));
                edits.extend(closing.map(|closing| (closing, String::new())));
            }
        }
    }
}

/// The marker of an item and what is known about its task.
struct ItemLine {
    marker_end: usize,
    text_start: usize,
    task: Option<(Range<usize>, bool)>,
}

/// Makes headings of a level out of the selected lines, or text again when all of them are.
pub fn toggle_heading(mut note: Note, selections: &Selections, level: u8) -> Answer {
    let level = level.clamp(1, 6);
    let mut kinds: Vec<_> = note
        .selected_lines(selections)
        .into_iter()
        .filter(|line| note.item_on(line).is_none_or(|item| item.task.is_none()))
        .map(|line| note.line_kind(&line))
        .filter(|kind| !matches!(kind, LineKind::Other))
        .collect();
    if kinds.iter().any(|kind| !matches!(kind, LineKind::Blank(_))) {
        kinds.retain(|kind| !matches!(kind, LineKind::Blank(_)));
    }
    let is_on = kinds
        .iter()
        .all(|kind| matches!(kind, LineKind::Heading { level: is, .. } if *is == level));
    let hashes = "#".repeat(level.into());
    let mut edits = Edits::new();
    for kind in kinds {
        match kind {
            LineKind::Text(start) | LineKind::Blank(start) => {
                edits.push((start..start, format!("{hashes} ")));
            }
            LineKind::Heading { start, markers, .. } => match markers {
                Markers::Setext(underline) => {
                    if !is_on {
                        edits.push((start..start, format!("{hashes} ")));
                    }
                    edits.push((underline, String::new()));
                }
                markers @ Markers::Atx { .. } if is_on => markers.remove(&note, &mut edits),
                Markers::Atx { opening, .. } => {
                    let old = note.source()[opening.clone()].trim_end().len();
                    edits.push((opening.start..opening.start + old, hashes.clone()));
                }
            },
            LineKind::Other => {}
        }
    }
    let changes = note.edit(edits)?;
    note.finish(follow(selections, &changes))
}

/// Makes tasks out of the selected lines, or items without a check box when all of them are tasks.
pub fn toggle_task(mut note: Note, selections: &Selections) -> Answer {
    let edits = note.task_edits(selections);
    let changes = note.edit(edits)?;
    note.finish(follow(selections, &changes))
}

/// The edits that complete a task on `today`, or open it again. `marker` is its check box.
///
/// A task that repeats goes to its next day and stays open. Without a date for today only the check
/// box changes.
pub(crate) fn complete_task(
    source: &str,
    marker: Range<usize>,
    is_done: bool,
    today: Option<Date>,
) -> Edits {
    let toggled = today.and_then(|today| markdown::toggle_task(source, marker.start, today));
    match toggled {
        Some(toggled) => {
            let replacements = toggled.patch.replacements().iter();
            replacements
                .map(|replacement| (replacement.range.clone(), replacement.text.clone()))
                .collect()
        }
        None => {
            let state = if is_done { " " } else { "x" };
            vec![(marker.start + 1..marker.end - 1, state.to_owned())]
        }
    }
}

/// Checks the selected tasks as done on `today`, or opens them again when all of them are done.
/// Lines without any task become tasks.
pub fn toggle_task_done(mut note: Note, selections: &Selections, today: Option<Date>) -> Answer {
    let mut tasks: Vec<_> = note
        .selected_lines(selections)
        .iter()
        .filter_map(|line| note.item_around(line)?.task)
        .collect();
    tasks.dedup_by_key(|(marker, _)| marker.start);
    let opens = tasks.iter().all(|(_, is_done)| *is_done);
    let edits = if tasks.is_empty() {
        note.task_edits(selections)
    } else {
        tasks
            .into_iter()
            .filter(|(_, is_done)| *is_done == opens)
            .flat_map(|(marker, is_done)| complete_task(note.source(), marker, is_done, today))
            .collect()
    };
    let changes = note.edit(edits)?;
    note.finish(follow(selections, &changes))
}

impl Note {
    pub(super) fn selected_lines(&self, selections: &Selections) -> Vec<Range<usize>> {
        let mut lines: Vec<_> = selections
            .iter()
            .flat_map(|selection| self.lines(selection))
            .collect();
        lines.dedup();
        lines
    }

    fn task_edits(&self, selections: &Selections) -> Edits {
        let mut items = Vec::new();
        let mut texts = Vec::new();
        let mut blank = Vec::new();
        for line in self.selected_lines(selections) {
            if let Some(item) = self.item_around(&line) {
                items.push(item);
                continue;
            }
            match self.line_kind(&line) {
                LineKind::Text(start) => texts.push(start),
                LineKind::Blank(start) => blank.push(start),
                LineKind::Heading { .. } | LineKind::Other => {}
            }
        }
        items.dedup_by_key(|item| item.marker_end);
        if items.is_empty() && texts.is_empty() {
            texts = blank;
        }
        if texts.is_empty() && items.iter().all(|item| item.task.is_some()) {
            return items
                .into_iter()
                .filter_map(|item| Some((item.task?.0.start..item.text_start, String::new())))
                .collect();
        }
        let checkboxes = items
            .into_iter()
            .filter(|item| item.task.is_none())
            .map(|item| {
                let is_apart = item.text_start > item.marker_end;
                let gap = if is_apart { "" } else { " " };
                (item.text_start..item.text_start, format!("{gap}{OPEN}"))
            });
        let new_items = texts
            .into_iter()
            .map(|start| (start..start, format!("- {OPEN}")));
        checkboxes.chain(new_items).collect()
    }

    pub(super) fn line_kind(&self, line: &Range<usize>) -> LineKind {
        let place = self.place(line.start);
        let start = self.text_start_on(&place, line);
        let in_frontmatter = self
            .document()
            .frontmatter()
            .is_some_and(|frontmatter| line.start < frontmatter.range().end);
        if in_frontmatter {
            return LineKind::Other;
        }
        let Some((section, block)) = place.leaf else {
            let is_blank = self.source()[start..line.end].trim().is_empty();
            return if is_blank {
                LineKind::Blank(start)
            } else {
                LineKind::Other
            };
        };
        match &block.kind {
            BlockKind::Paragraph(_) => LineKind::Text(start),
            BlockKind::Heading(heading) => {
                let span = section.resolve(block.span);
                let markers = match heading.markers {
                    HeadingMarkers::Atx { opening, closing } => Markers::Atx {
                        opening: section.resolve(opening),
                        closing: closing.map(|closing| section.resolve(closing)),
                    },
                    HeadingMarkers::Setext { underline } => {
                        let underline = section.resolve(underline);
                        let row = self.text().row_at(underline.start);
                        Markers::Setext(self.text().line_range(row - 1).end..underline.end)
                    }
                };
                LineKind::Heading {
                    level: heading.level,
                    start: span.start,
                    markers,
                }
            }
            _ => LineKind::Other,
        }
    }

    /// Where the text of a line starts after the markers of the containers around it.
    pub(super) fn text_start_on(&self, place: &Place, line: &Range<usize>) -> usize {
        let is_here = |marker: &Range<usize>| line.start <= marker.start && marker.end <= line.end;
        let after_markers = place
            .levels
            .iter()
            .filter_map(|level| match level.container {
                Container::Quote(quote) => quote
                    .markers
                    .iter()
                    .map(|marker| level.resolve(*marker))
                    .find(is_here)
                    .map(|marker| marker.end),
                _ => Some(level.marker())
                    .filter(is_here)
                    .map(|_| self.text_start(level)),
            })
            .fold(line.start, usize::max);
        after_markers + blanks(&self.source()[after_markers..line.end])
    }

    /// `offset`, or where the text of its line starts when that is further on.
    pub(super) fn after_line_markers(&self, offset: usize) -> usize {
        let start = self.text_start_on(&self.place(offset), &self.line(offset));
        offset.max(start)
    }

    /// The innermost item with text on a line.
    fn item_around(&self, line: &Range<usize>) -> Option<ItemLine> {
        let place = self.place(line.start);
        let level = place.levels[place.innermost_item()?];
        let Container::Item { item, .. } = level.container else {
            return None;
        };
        Some(ItemLine {
            marker_end: level.marker().end,
            text_start: self.text_start(&level),
            task: item
                .task
                .map(|task| (level.resolve(task.span), task.checked)),
        })
    }

    /// The innermost item whose marker is on a line.
    fn item_on(&self, line: &Range<usize>) -> Option<ItemLine> {
        self.item_around(line)
            .filter(|item| line.start < item.marker_end && item.marker_end <= line.end)
    }
}
