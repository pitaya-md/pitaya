use std::ops::Range;

use formula::Display;
use markdown::{Block, BlockKind, Document, Inline, InlineKind, Piece};

/// A formula, a drawing or a diagram in the source of a note.
pub(crate) struct DrawnSource {
    /// A block ends before the break of its last line.
    pub range: Range<usize>,
    pub content: DrawnContent,
}

pub(crate) enum DrawnContent {
    Formula { text: String, display: Display },
    Drawing(String),
    Mermaid(String),
}

/// Those in the pieces that `range` touches, from the first one on.
pub(crate) fn drawn_sources(
    source: &str,
    document: &Document,
    range: Range<usize>,
) -> Vec<DrawnSource> {
    let mut reader = Reader {
        source,
        found: Vec::new(),
    };
    for piece in document.pieces_in(range) {
        for block in piece.blocks() {
            reader.block(piece, block);
        }
    }
    reader.found
}

struct Reader<'a> {
    source: &'a str,
    found: Vec<DrawnSource>,
}

impl Reader<'_> {
    fn block(&mut self, piece: Piece, block: &Block) {
        let text = |span| &self.source[piece.resolve(span)];
        let lines = |lines: &[markdown::Line]| {
            let lines = lines.iter().map(|line| text(line.span));
            lines.collect::<Vec<_>>().join("\n")
        };
        let drawn = match &block.kind {
            BlockKind::Math(math) => Some((
                piece.resolve(math.opening).start..piece.resolve(math.closing).end,
                DrawnContent::Formula {
                    text: lines(&math.lines),
                    display: Display::Block,
                },
            )),
            // Without its closing fence it is still being written, and would take the rest of the note.
            BlockKind::Code(code) => code.fence.and_then(|fence| {
                let closing = piece.resolve(fence.closing?);
                let language = text(fence.info).split_whitespace().next()?;
                let range = piece.resolve(fence.opening).start..closing.end;
                let content = match language {
                    _ if drawing::is_drawing(language) => DrawnContent::Drawing,
                    _ if language.eq_ignore_ascii_case(mermaid::LANGUAGE) => DrawnContent::Mermaid,
                    _ => return None,
                };
                Some((range, content(lines(&code.lines))))
            }),
            _ => None,
        };
        self.found
            .extend(drawn.map(|(range, content)| DrawnSource { range, content }));
        for inline in block.inlines() {
            self.inline(piece, inline);
        }
        for child in piece.children(block) {
            self.block(piece, child);
        }
    }

    fn inline(&mut self, piece: Piece, inline: &Inline) {
        if let InlineKind::Math(math) = &inline.kind {
            // In a table it has parts, without the backslash of `\|`.
            let parts = math.content.iter();
            let text = parts.map(|part| &self.source[piece.resolve(*part)]);
            self.found.push(DrawnSource {
                content: DrawnContent::Formula {
                    text: text.collect(),
                    display: Display::Inline,
                },
                range: piece.resolve(inline.span),
            });
        }
        for child in inline.kind.children() {
            self.inline(piece, child);
        }
    }
}
