//! What can be folded in a note: sections, items of lists, quotes and code.

use markdown::{Block, BlockKind, Document, Piece};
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

/// Everything that can be folded, in order. Folds are inside of each other or apart.
pub fn foldable(source: &str, document: &Document) -> Vec<Range<usize>> {
    foldable_in(source, document, 0..source.len())
}

/// What is folded from a line, when it can be. The longest when there are several.
pub fn foldable_at(source: &str, document: &Document, line: Range<usize>) -> Option<Range<usize>> {
    let folds = foldable_in(source, document, line.clone()).into_iter();
    folds
        .filter(|fold| line.start <= fold.start && fold.start <= line.end)
        .max_by_key(|fold| fold.end)
}

/// What can be folded in the pieces that `range` touches.
fn foldable_in(source: &str, document: &Document, range: Range<usize>) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for piece in document.pieces_in(range) {
        let mut folds = Folds {
            source,
            piece,
            found: std::mem::take(&mut found),
        };
        folds.visit(piece.blocks(), None);
        found = folds.found;
        for block in piece.blocks() {
            if let BlockKind::Heading(heading) = &block.kind {
                let block = piece.resolve(block.span);
                let end = section_end(source, document, block.end, heading.level);
                found.extend(after_line(source, last_line(source, &block), end));
            }
        }
    }
    found.sort_by_key(|fold| (fold.start, std::cmp::Reverse(fold.end)));
    found
}

/// Where the section ends that a heading of `level` starts before `after`.
fn section_end(source: &str, document: &Document, after: usize, level: u8) -> usize {
    let len = source.len();
    let next = document.pieces_in(after..len).find_map(|piece| {
        let mut blocks = piece.blocks().iter();
        let next = blocks.find(|block| {
            let starts_later = piece.resolve(block.span).start >= after;
            let is_heading = matches!(&block.kind, BlockKind::Heading(next) if next.level <= level);
            starts_later && is_heading
        })?;
        Some(piece.resolve(next.span).start)
    });
    next.map_or(len, |next| line_start(source, next))
}
