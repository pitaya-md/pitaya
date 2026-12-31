use std::ops::Range;

use editor::Snapshot;
use formula::Display;
use markdown::{Block, BlockKind, Document, Inline, InlineKind, Piece};

/// What a formula is drawn from. Equal ones share their picture.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Content {
    pub text: String,
    pub display: Display,
}

pub(crate) struct Source {
    pub content: Content,
    /// Whole lines for a block, without the last line break.
    pub range: Range<usize>,
}

/// The formulas of a note, in its order.
pub(crate) fn sources(document: &Document, text: &Snapshot) -> Vec<Source> {
    let mut reader = Reader {
        text,
        sources: Vec::new(),
    };
    for piece in document.pieces_in(0..document.len()) {
        for block in piece.blocks() {
            reader.block(piece, block);
        }
    }
    reader.sources
}

struct Reader<'a> {
    text: &'a Snapshot,
    sources: Vec<Source>,
}

impl Reader<'_> {
    fn block(&mut self, piece: Piece, block: &Block) {
        if let BlockKind::Math(math) = &block.kind {
            let lines = math.lines.iter();
            let lines = lines.map(|line| self.text.slice(piece.resolve(line.span)));
            let lines: Vec<_> = lines.collect();
            let (opening, closing) = (piece.resolve(math.opening), piece.resolve(math.closing));
            let start = self.text.line_range(self.text.row_at(opening.start)).start;
            let end = self.text.line_range(self.text.row_at(closing.start)).end;
            self.push(lines.join("\n"), Display::Block, start..end);
        }
        for inline in block.inlines() {
            self.inline(piece, inline);
        }
        for child in piece.children(block) {
            self.block(piece, child);
        }
    }

    fn inline(&mut self, piece: Piece, inline: &Inline) {
        if let InlineKind::Math(math) = &inline.kind {
            // One line only. In a table it has parts, without the backslash of `\|`.
            let parts = math.content.iter();
            let text = parts.map(|part| self.text.slice(piece.resolve(*part)));
            self.push(text.collect(), Display::Inline, piece.resolve(inline.span));
        }
        for child in inline.kind.children() {
            self.inline(piece, child);
        }
    }

    fn push(&mut self, text: String, display: Display, range: Range<usize>) {
        self.sources.push(Source {
            content: Content { text, display },
            range,
        });
    }
}
