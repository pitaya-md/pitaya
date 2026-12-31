use std::{ops::Range, sync::Arc};

use markdown::Document;
use vault::VaultPath;

use super::{
    outline::{Outline, Piece},
    tokens::estimate_tokens,
};
use crate::MemoryNote;

/// A piece of a note, exactly as the note has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Passage {
    pub path: VaultPath,
    pub origin: Origin,
    /// Memories that say otherwise, while the person has not decided which one is true.
    pub disagrees_with: Vec<VaultPath>,
    /// The headings that lead to the text, outermost first.
    pub trail: Vec<String>,
    /// The line of the note where the text starts, counted from 1.
    pub line: usize,
    /// Where `text` is in the note, in bytes.
    pub range: Range<usize>,
    pub text: String,
    /// The estimate for `text`.
    pub tokens: usize,
    /// The estimate for the section that `text` belongs to. Larger than `tokens` for a part of it.
    pub section_tokens: usize,
    /// The text stops before the end of a sentence, code block or table row that was too big.
    pub is_cut: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Memory(Arc<MemoryNote>),
    /// A person's own note, from a folder that the person added.
    Note,
}

/// A note as it is on disk now, and what it can offer.
pub(super) struct Source {
    pub note: vault::Note,
    pub origin: Origin,
    disagrees_with: Vec<VaultPath>,
    document: Document,
}

impl Source {
    /// Nothing when the note is too large to parse.
    pub fn new(note: vault::Note, origin: Origin, disagrees_with: Vec<VaultPath>) -> Option<Self> {
        let document = Document::parse(&note.text).ok()?;
        Some(Self {
            note,
            origin,
            disagrees_with,
            document,
        })
    }

    pub fn outline(&self) -> Outline<'_> {
        Outline::new(&self.note.text, &self.document)
    }

    pub fn memory(&self) -> Option<&Arc<MemoryNote>> {
        match &self.origin {
            Origin::Memory(memory) => Some(memory),
            Origin::Note => None,
        }
    }

    pub fn passage(&self, piece: Piece) -> Passage {
        let source = &*self.note.text;
        let text = source[piece.range.clone()].to_owned();
        Passage {
            path: self.note.path.clone(),
            origin: self.origin.clone(),
            disagrees_with: self.disagrees_with.clone(),
            line: 1 + source[..piece.range.start].matches('\n').count(),
            tokens: estimate_tokens(&text),
            section_tokens: estimate_tokens(&source[piece.section]),
            trail: piece.trail,
            range: piece.range,
            text,
            is_cut: false,
        }
    }
}

impl Passage {
    /// The text below its own heading, which often says half of it.
    pub(super) fn with_heading(&self) -> String {
        let heading = self.trail.last().map_or("", String::as_str);
        format!("{heading}\n{}", self.text)
    }

    /// Keeps what fits in `tokens`, up to the end of a word where there is one.
    pub(super) fn cut(&mut self, tokens: usize) {
        if self.tokens <= tokens {
            return;
        }
        let ends: Vec<usize> = self.text.char_indices().map(|(offset, _)| offset).collect();
        let fitting = ends.partition_point(|end| estimate_tokens(&self.text[..*end]) <= tokens);
        let end = fitting.checked_sub(1).map_or(0, |last| ends[last]);
        let kept = &self.text[..end];
        let kept = match kept.rfind(char::is_whitespace) {
            Some(space) if space * 2 > end => &kept[..space],
            _ => kept,
        };
        self.text.truncate(kept.trim_end().len());
        self.range.end = self.range.start + self.text.len();
        self.tokens = estimate_tokens(&self.text);
        self.is_cut = true;
    }
}
