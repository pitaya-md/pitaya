use markdown::{Block, BlockKind, Document, Inline, InlineKind, Piece};

/// Whether text at a caret is taken as it is: in code, formulas, HTML, comments and frontmatter.
pub fn is_verbatim(document: &Document, caret: usize) -> bool {
    let frontmatter = document.frontmatter();
    if frontmatter.is_some_and(|frontmatter| caret < frontmatter.range().end) {
        return true;
    }
    let mut pieces = document.pieces_in(caret.saturating_sub(1)..caret + 1);
    pieces.any(|piece| {
        let mut blocks = piece.blocks().iter();
        blocks.any(|block| is_in_block(piece, block, caret))
    })
}

/// Whether a caret is in a block of code, also in its fences.
pub fn is_in_code_block(document: &Document, caret: usize) -> bool {
    fn is_in(piece: Piece, block: &Block, caret: usize) -> bool {
        let range = piece.resolve(block.span);
        if caret <= range.start || range.end < caret {
            return false;
        }
        matches!(block.kind, BlockKind::Code(_))
            || (piece.children(block)).any(|child| is_in(piece, child, caret))
    }
    let mut pieces = document.pieces_in(caret.saturating_sub(1)..caret + 1);
    pieces.any(|piece| (piece.blocks().iter()).any(|block| is_in(piece, block, caret)))
}

fn is_in_block(piece: Piece, block: &Block, caret: usize) -> bool {
    let range = piece.resolve(block.span);
    if caret < range.start || range.end < caret {
        return false;
    }
    match block.kind {
        // The end of code that is not closed yet is in the code too.
        BlockKind::Code(_) | BlockKind::Math(_) | BlockKind::Html(_) | BlockKind::Comment(_) => {
            range.start < caret
        }
        _ => {
            block
                .inlines()
                .any(|inline| is_in_inline(piece, inline, caret))
                || piece
                    .children(block)
                    .any(|child| is_in_block(piece, child, caret))
        }
    }
}

fn is_in_inline(piece: Piece, inline: &Inline, caret: usize) -> bool {
    let range = piece.resolve(inline.span);
    if caret <= range.start || range.end <= caret {
        return false;
    }
    match inline.kind {
        InlineKind::Code(_) | InlineKind::Math(_) | InlineKind::Comment(_) => true,
        _ => {
            let mut children = inline.kind.children().iter();
            children.any(|child| is_in_inline(piece, child, caret))
        }
    }
}
