use super::Answer;
use editor::{Bias, ChangeSet, EditError, LineEnding, Selection, Selections, Snapshot};
use markdown::{Document, Edit};
use std::ops::Range;

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error(transparent)]
    Edit(#[from] EditError),
    #[error(transparent)]
    Parse(#[from] markdown::Error),
}

/// What a command makes of a note.
#[derive(Clone, Debug)]
pub struct Edited {
    pub changes: ChangeSet,
    pub selections: Selections,
}

/// Replacements of ranges of one text.
pub(super) type Edits = Vec<(Range<usize>, String)>;

/// The text that a command works on. It changes step by step, and the steps become one change.
#[derive(Clone, Debug)]
pub struct Note {
    text: Snapshot,
    source: String,
    document: Document,
    line_ending: LineEnding,
    changes: ChangeSet,
}

impl Note {
    pub fn parse(text: &Snapshot, line_ending: LineEnding) -> Result<Self, CommandError> {
        let document = Document::parse(&text.to_string())?;
        Self::new(text, document, line_ending)
    }

    /// `document` is the parsed `text`. New lines end with `line_ending`.
    pub fn new(
        text: &Snapshot,
        document: Document,
        line_ending: LineEnding,
    ) -> Result<Self, CommandError> {
        Ok(Self {
            source: text.to_string(),
            changes: ChangeSet::new(text, [(0..0, "")])?,
            text: text.clone(),
            document,
            line_ending,
        })
    }

    pub(super) fn source(&self) -> &str {
        &self.source
    }

    pub(super) fn text(&self) -> &Snapshot {
        &self.text
    }

    pub(super) fn document(&self) -> &Document {
        &self.document
    }

    pub(super) fn line_break(&self) -> &'static str {
        self.line_ending.as_str()
    }

    /// The line with `offset`, without its break.
    pub(super) fn line(&self, offset: usize) -> Range<usize> {
        self.text.line_range(self.text.row_at(offset))
    }

    /// The lines that a selection touches. One that ends at the start of a line does not touch that
    /// line.
    pub(super) fn lines(&self, selection: Selection) -> impl Iterator<Item = Range<usize>> {
        let range = selection.range();
        let first = self.text.row_at(range.start);
        let mut last = self.text.row_at(range.end);
        if last > first && self.text.line_range(last).start == range.end {
            last -= 1;
        }
        (first..=last).map(|row| self.text.line_range(row))
    }

    /// Changes the text and returns how, for mapping offsets. An edit that is there twice counts
    /// once.
    pub(super) fn edit(&mut self, mut edits: Edits) -> Result<ChangeSet, CommandError> {
        edits.sort_by_key(|(range, _)| (range.start, range.end));
        edits.dedup();
        let changes = ChangeSet::new(&self.text, edits)?;
        let (Some(first), Some(last)) = (changes.edits().first(), changes.edits().last()) else {
            return Ok(changes);
        };
        let replaced = first.range.start..last.range.end;
        let after = self.text.apply(&changes);
        let inserted = replaced.start..after.len() - (self.source.len() - replaced.end);
        self.source
            .replace_range(replaced.clone(), &after.slice(inserted.clone()));
        self.document.edit(
            &self.source,
            &Edit {
                range: replaced,
                inserted: inserted.len(),
            },
        )?;
        self.text = after;
        self.changes = self.changes.compose(&changes);
        Ok(changes)
    }

    /// Deletes what is selected and returns the carets that are left.
    pub(super) fn delete_selected(
        &mut self,
        selections: &Selections,
    ) -> Result<Selections, CommandError> {
        if selections.iter().all(|selection| selection.is_caret()) {
            return Ok(selections.clone());
        }
        let edits = selections
            .iter()
            .map(|selection| (selection.range(), String::new()))
            .collect();
        let changes = self.edit(edits)?;
        Ok(selections.transform(|selection| {
            Selection::caret(changes.map_offset(selection.head, Bias::Left))
        }))
    }

    pub(super) fn finish(self, selections: Selections) -> Answer {
        Ok(Some(Edited {
            changes: self.changes,
            selections,
        }))
    }
}

/// Moves selections along with a change. Text that is inserted at the edge of a selection stays
/// outside of it, and text inserted at a caret goes before the caret.
pub(super) fn follow(selections: &Selections, changes: &ChangeSet) -> Selections {
    selections.transform(|selection| moved(selection, changes))
}

pub(super) fn moved(selection: Selection, changes: &ChangeSet) -> Selection {
    let range = selection.range();
    let start = changes.map_offset(range.start, Bias::Right);
    let end = changes.map_offset(range.end, Bias::Left).max(start);
    if selection.is_caret() {
        Selection::caret(start)
    } else if selection.is_reversed() {
        Selection::new(end, start)
    } else {
        Selection::new(start, end)
    }
}
