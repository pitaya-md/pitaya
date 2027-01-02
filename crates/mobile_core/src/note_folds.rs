use std::ops::Range;

use markdown::Document;
use note_text::{foldable, foldable_at};
use text::{Bias, ChangeSet, Snapshot};

/// The lines that the person folded in a note, from the end of the line that stays to the end of the
/// last one. Folds are inside of each other or apart. What changes them returns the ranges that then
/// look different.
#[derive(Default)]
pub(crate) struct Folds {
    ranges: Vec<Range<usize>>,
    /// What plugins fold beside what Markdown does, in order.
    added: Vec<Range<usize>>,
}

impl Folds {
    /// Those that reach into `range`, in order.
    pub fn in_range(&self, range: Range<usize>) -> impl Iterator<Item = &Range<usize>> {
        (self.ranges.iter()).filter(move |fold| fold.start < range.end && range.start <= fold.end)
    }

    pub fn is_folded(&self, line: &Range<usize>) -> bool {
        self.at(line).next().is_some()
    }

    fn at(&self, line: &Range<usize>) -> impl Iterator<Item = &Range<usize>> {
        (self.ranges.iter()).filter(|fold| line.start <= fold.start && fold.start <= line.end)
    }

    /// Takes what plugins fold, from the end of a line to the end of a later one.
    pub fn set_added(
        &mut self,
        added: Vec<Range<usize>>,
        source: &str,
        document: &Document,
        text: &Snapshot,
    ) -> Vec<Range<usize>> {
        self.added = added;
        self.added.sort_by_key(|fold| fold.start);
        let Self { ranges, added } = self;
        let is_stale = |fold: &mut Range<usize>| {
            let line = text.line_range(text.row_at(fold.start));
            foldable_at(source, document, line).as_ref() != Some(fold) && !added.contains(fold)
        };
        ranges.extract_if(.., is_stale).collect()
    }

    fn foldable(&self, source: &str, document: &Document) -> Vec<Range<usize>> {
        let mut folds = foldable(source, document);
        for fold in &self.added {
            if let Err(index) = folds.binary_search_by_key(&fold.start, |known| known.start) {
                folds.insert(index, fold.clone());
            }
        }
        folds
    }

    /// Folds or opens a line. One that cannot be folded folds what it is in.
    pub fn toggle(
        &mut self,
        source: &str,
        document: &Document,
        line: Range<usize>,
    ) -> Vec<Range<usize>> {
        if self.is_folded(&line) {
            return self.open_line(&line);
        }
        let own = foldable_at(source, document, line.clone());
        let fold = own.or_else(|| added_at(&self.added, &line)).or_else(|| {
            let around = self.foldable(source, document).into_iter();
            around
                .filter(|fold| fold.start < line.start && line.end <= fold.end)
                .max_by_key(|fold| fold.start)
        });
        self.add(fold.into_iter().collect())
    }

    pub fn open_line(&mut self, line: &Range<usize>) -> Vec<Range<usize>> {
        self.open(|fold| line.start <= fold.start && fold.start <= line.end)
    }

    pub fn fold_all(&mut self, source: &str, document: &Document) -> Vec<Range<usize>> {
        let mut folds = self.foldable(source, document);
        let mut end = 0;
        folds.retain(|fold| {
            let is_outermost = fold.start >= end;
            end = end.max(fold.end);
            is_outermost
        });
        self.add(folds)
    }

    fn add(&mut self, mut folds: Vec<Range<usize>>) -> Vec<Range<usize>> {
        folds.retain(|fold| !self.ranges.contains(fold));
        self.ranges.extend(folds.iter().cloned());
        self.ranges.sort_by_key(|fold| fold.start);
        folds
    }

    pub fn open(&mut self, is_opened: impl Fn(&Range<usize>) -> bool) -> Vec<Range<usize>> {
        self.ranges.extract_if(.., |fold| is_opened(fold)).collect()
    }

    /// The folds with one of `places` between their lines, where no cursor can be seen.
    pub fn around(&self, places: &[usize]) -> Vec<Range<usize>> {
        let has_place = |fold: &&Range<usize>| {
            (places.iter()).any(|place| fold.start < *place && *place <= fold.end)
        };
        self.ranges.iter().filter(has_place).cloned().collect()
    }

    /// Moves along with an edit. What an edit made something else opens.
    pub fn follow(
        &mut self,
        source: &str,
        document: &Document,
        text: &Snapshot,
        changes: &ChangeSet,
    ) -> Vec<Range<usize>> {
        let mut different = Vec::new();
        let moved = |offset| changes.map_offset(offset, Bias::Right);
        let is_line_end = |offset| text.line_range(text.row_at(offset)).end == offset;
        self.added.retain_mut(|fold| {
            *fold = moved(fold.start)..moved(fold.end);
            fold.start < fold.end && is_line_end(fold.start) && is_line_end(fold.end)
        });
        let added = &self.added;
        self.ranges.retain_mut(|fold| {
            let moved = moved(fold.start)..moved(fold.end);
            let line = text.line_range(text.row_at(moved.start));
            let now = foldable_at(source, document, line.clone());
            let now = now.or_else(|| added_at(added, &line));
            let now = now.filter(|now| now.start == moved.start);
            if now.as_ref() != Some(&moved) {
                different.extend([moved].into_iter().chain(now.clone()));
            }
            now.map(|now| *fold = now).is_some()
        });
        different
    }
}

fn added_at(added: &[Range<usize>], line: &Range<usize>) -> Option<Range<usize>> {
    let index = added.binary_search_by_key(&line.end, |fold| fold.start);
    Some(added[index.ok()?].clone())
}
