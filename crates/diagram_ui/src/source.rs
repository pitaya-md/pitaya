use std::ops::Range;

use editor::Snapshot;
use markdown::{Block, BlockKind, Document, Section};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Kind {
    Drawing,
    Mermaid,
}

impl Kind {
    fn of(language: &str) -> Option<Self> {
        match language {
            _ if drawing::is_drawing(language) => Some(Self::Drawing),
            _ if language.eq_ignore_ascii_case(mermaid::LANGUAGE) => Some(Self::Mermaid),
            _ => None,
        }
    }
}

/// What a picture is made from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Content {
    pub kind: Kind,
    pub text: String,
}

/// A code block that shows as a picture.
pub(crate) struct Source {
    pub content: Content,
    /// Whole lines, without the last line break.
    pub range: Range<usize>,
    /// Each line of the content.
    lines: Vec<Range<usize>>,
}

impl Source {
    /// The drawings in the text of a note as it is now, with their ids.
    pub fn drawings(text: &Snapshot) -> Vec<(String, Self)> {
        let Ok(document) = Document::parse(&text.to_string()) else {
            return Vec::new();
        };
        let sources = sources(&document, text).into_iter();
        let drawings = sources.filter(|source| source.content.kind == Kind::Drawing);
        drawings
            .filter_map(|source| Some((drawing::id_of(&source.content.text)?, source)))
            .collect()
    }

    /// What the Mermaid diagrams in the text of a note have in them.
    pub fn diagrams(text: &Snapshot) -> Vec<Content> {
        let Ok(document) = Document::parse(&text.to_string()) else {
            return Vec::new();
        };
        let contents = sources(&document, text).into_iter().map(|it| it.content);
        contents.filter(|it| it.kind == Kind::Mermaid).collect()
    }

    /// Where a part of the content is in the note.
    pub fn in_note(&self, part: &Range<usize>) -> Range<usize> {
        let place = |mut offset: usize| {
            for line in &self.lines {
                if offset <= line.len() {
                    return line.start + offset;
                }
                offset -= line.len() + 1;
            }
            self.lines.last().map_or(self.range.end, |line| line.end)
        };
        place(part.start)..place(part.end)
    }
}

/// The blocks of a note that show as pictures. One without its closing fence is still being
/// written, and would take the rest of the note with it.
pub(crate) fn sources(document: &Document, text: &Snapshot) -> Vec<Source> {
    let mut sources = Vec::new();
    for section in document.sections() {
        for block in section.blocks() {
            visit(section, block, text, &mut sources);
        }
    }
    sources
}

fn visit(section: Section, block: &Block, text: &Snapshot, sources: &mut Vec<Source>) {
    let BlockKind::Code(code) = &block.kind else {
        for (section, child) in section.children(block) {
            visit(section, child, text, sources);
        }
        return;
    };
    let Some((fence, closing)) = code.fence.and_then(|fence| Some((fence, fence.closing?))) else {
        return;
    };
    let info = text.slice(section.resolve(fence.info));
    let Some(kind) = info.split_whitespace().next().and_then(Kind::of) else {
        return;
    };
    let lines = code.lines.iter();
    let lines: Vec<_> = lines.map(|line| section.resolve(line.span)).collect();
    let content = lines.iter().map(|line| text.slice(line.clone()));
    let start = text.line_range(text.row_at(section.resolve(fence.opening).start));
    let end = text.line_range(text.row_at(section.resolve(closing).start));
    sources.push(Source {
        content: Content {
            kind,
            text: content.collect::<Vec<_>>().join("\n"),
        },
        range: start.start..end.end,
        lines,
    });
}
