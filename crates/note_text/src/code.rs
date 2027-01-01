//! Which code of a note gets colors, and the colors of it.

use crate::highlight::{Language, Token, highlight};
use markdown::{Block, BlockKind, CodeBlock, Document, Piece};
use std::ops::Range;
use text::{Bias, ChangeSet, Snapshot};

/// A code block in a language that has colors.
#[derive(Clone, Debug)]
pub struct Code {
    pub start: usize,
    pub language: &'static Language,
    pub lines: Vec<Range<usize>>,
}

/// The parts of a note that were decorated again, and the code in them.
#[derive(Default)]
pub struct Uncolored {
    pub ranges: Vec<Range<usize>>,
    pub code: Vec<Code>,
}

impl Uncolored {
    /// Adds a range with its code. It takes the place of what is known about it.
    pub fn add(&mut self, range: Range<usize>, code: Vec<Code>) {
        self.ranges
            .retain(|known| known.start < range.start || range.end < known.end);
        self.code.retain(|known| !range.contains(&known.start));
        self.ranges.push(range);
        self.code.extend(code);
    }

    pub fn map(&mut self, changes: &ChangeSet) {
        for range in &mut self.ranges {
            *range = widened(range, changes);
        }
        for code in &mut self.code {
            code.start = changes.map_offset(code.start, Bias::Right);
            for line in &mut code.lines {
                *line = widened(line, changes);
            }
        }
    }
}

pub fn widened(range: &Range<usize>, changes: &ChangeSet) -> Range<usize> {
    let start = changes.map_offset(range.start, Bias::Left);
    start..changes.map_offset(range.end, Bias::Right).max(start)
}

/// The language that the text after a fence names.
pub fn language(info: &str) -> Option<&'static Language> {
    Language::named(language_name(info))
}

pub fn language_name(info: &str) -> &str {
    let name = info.trim_start_matches(['{', '.', ' ']);
    let end = name.find([' ', '\t', ',', '{', '}', ':']);
    &name[..end.unwrap_or(name.len())]
}

/// The tokens of a code block, line by line.
fn tokens(text: &Snapshot, code: &Code) -> Vec<(Range<usize>, Token)> {
    let mut source = String::new();
    let mut starts = Vec::with_capacity(code.lines.len());
    for line in &code.lines {
        starts.push(source.len());
        source.push_str(&text.slice(line.clone()));
        source.push('\n');
    }
    let mut tokens = Vec::new();
    let mut row = 0;
    for (range, token) in highlight(&source, code.language) {
        while starts.get(row + 1).is_some_and(|next| *next <= range.start) {
            row += 1;
        }
        for (start, line) in starts.iter().zip(&code.lines).skip(row) {
            if *start >= range.end {
                break;
            }
            let from = range.start.max(*start) - start;
            let to = (range.end - start).min(line.len());
            if from < to {
                tokens.push((line.start + from..line.start + to, token));
            }
        }
    }
    tokens
}

/// Colors for the ranges of a text, which are in order and apart from each other.
pub struct Colored {
    pub text: Snapshot,
    pub ranges: Vec<Range<usize>>,
    pub tokens: Vec<(Range<usize>, Token)>,
}

impl Colored {
    pub fn new(text: Snapshot, uncolored: Uncolored) -> Self {
        let Uncolored {
            mut ranges,
            mut code,
        } = uncolored;
        ranges.sort_unstable_by_key(|range| range.start);
        ranges.dedup_by(|next, range| {
            let touches = next.start <= range.end;
            if touches {
                range.end = range.end.max(next.end);
            }
            touches
        });
        code.sort_unstable_by_key(|code| code.start);
        Self {
            tokens: code.iter().flat_map(|code| tokens(&text, code)).collect(),
            ranges,
            text,
        }
    }
}

/// The code of the block that starts at `offset`, without the markers of quotes around it.
pub fn code_at(source: &str, document: &Document, offset: usize) -> Option<String> {
    document
        .pieces_in(offset..offset)
        .find_map(|piece| find_code(piece, piece.blocks(), offset).map(|code| (piece, code)))
        .map(|(piece, code)| {
            let lines = code.lines.iter().map(|line| {
                let text = &source[piece.resolve(line.span)];
                " ".repeat(line.padding.into()) + text
            });
            lines.collect::<Vec<_>>().join("\n")
        })
}

fn find_code<'a>(
    piece: Piece<'a>,
    blocks: impl IntoIterator<Item = &'a Block>,
    offset: usize,
) -> Option<&'a CodeBlock> {
    blocks.into_iter().find_map(|block| {
        let range = piece.resolve(block.span);
        match &block.kind {
            BlockKind::Code(code) if range.start == offset => Some(code),
            _ if range.start <= offset && offset < range.end => {
                let children: Vec<_> = piece.children(block).collect();
                find_code(piece, children, offset)
            }
            _ => None,
        }
    })
}
