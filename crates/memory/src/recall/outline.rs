use std::ops::Range;

use markdown::{Block, BlockKind, Document, HeadingMarkers, Inline, InlineKind, Section};

use super::{sentence::sentences, tokens::estimate_tokens};

/// A section up to this size stays whole. A longer one is offered in parts of at most this size.
pub(super) const LONG_SECTION: usize = 300;
/// A shorter part says little on its own, so it stays with its neighbour.
const SHORT_PART: usize = 40;

/// The sections of a note. A section runs from its heading to the next one of any level.
pub(super) struct Outline<'a> {
    source: &'a str,
    parts: Vec<Part<'a>>,
}

struct Part<'a> {
    heading: Option<Heading>,
    /// Places in `Outline::parts` of the headings above this one, outermost first.
    parents: Vec<usize>,
    blocks: Vec<(Section<'a>, &'a Block)>,
    /// The text below the heading.
    body: Range<usize>,
}

struct Heading {
    level: u8,
    text: Range<usize>,
    span: Range<usize>,
}

/// Where a passage is, before anything is copied out of the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    pub trail: Vec<String>,
    pub range: Range<usize>,
    /// The section that holds the piece.
    pub section: Range<usize>,
}

impl<'a> Outline<'a> {
    pub fn new(source: &'a str, document: &'a Document) -> Self {
        let mut parts = vec![Part {
            heading: None,
            parents: Vec::new(),
            blocks: Vec::new(),
            body: 0..0,
        }];
        let mut open: Vec<(u8, usize)> = Vec::new();
        for section in document.sections() {
            for block in section.blocks() {
                if let BlockKind::Heading(heading) = &block.kind {
                    open.retain(|(level, _)| *level < heading.level);
                    let parents = open.iter().map(|(_, index)| *index).collect();
                    open.push((heading.level, parts.len()));
                    let span = trimmed(source, section.resolve(block.span));
                    parts.push(Part {
                        body: span.end..span.end,
                        heading: Some(Heading {
                            level: heading.level,
                            text: heading_text(source, section, heading),
                            span,
                        }),
                        parents,
                        blocks: Vec::new(),
                    });
                } else if let Some(part) = parts.last_mut() {
                    let range = trimmed(source, section.resolve(block.span));
                    if range.is_empty() {
                        continue;
                    }
                    if part.blocks.is_empty() {
                        part.body = range;
                    } else {
                        part.body.end = part.body.end.max(range.end);
                    }
                    part.blocks.push((section, block));
                }
            }
        }
        Self { source, parts }
    }

    /// Every passage of the note, in order. None is larger than `limit` or than a long section,
    /// except a sentence, code block, table row or other piece that cannot be divided.
    pub fn pieces(&self, limit: usize) -> Vec<Piece> {
        let limit = limit.min(LONG_SECTION);
        let mut pieces = Vec::new();
        for (index, part) in self.parts.iter().enumerate() {
            let Some(whole) = self.whole(index) else {
                continue;
            };
            if part.blocks.is_empty() || self.size(&whole.range) <= limit {
                pieces.push(whole);
                continue;
            }
            let ranges = self.divide_section(part, limit);
            pieces.extend(ranges.into_iter().map(|range| Piece {
                range,
                ..whole.clone()
            }));
        }
        pieces
    }

    /// The sections, with everything below them, whose trail is or ends with `heading`.
    pub fn sections(&self, heading: &str) -> Vec<Piece> {
        let wanted = normalized(heading);
        (0..self.parts.len())
            .filter(|index| {
                let trail = self.trail_to(*index);
                (0..trail.len())
                    .any(|from| normalized(&trail[from..].join(TRAIL_SEPARATOR)) == wanted)
            })
            .map(|index| self.with_subsections(index))
            .collect()
    }

    /// The text before the first heading, or else the whole note.
    pub fn opening(&self) -> Option<Piece> {
        if let Some(opening) = self.whole(0) {
            return Some(opening);
        }
        let first = self.parts.iter().find_map(|part| part.heading.as_ref())?;
        let end = self
            .parts
            .last()
            .map_or(first.span.end, |part| part.body.end);
        let range = first.span.start..end;
        Some(Piece {
            trail: Vec::new(),
            section: range.clone(),
            range,
        })
    }

    /// The text of a section without the sections below it. A heading with nothing below it is its
    /// own text, because the title of a memory can be all of it.
    fn whole(&self, index: usize) -> Option<Piece> {
        let part = &self.parts[index];
        if !part.blocks.is_empty() {
            return Some(Piece {
                trail: self.trail_to(index),
                range: part.body.clone(),
                section: part.body.clone(),
            });
        }
        let heading = part.heading.as_ref()?;
        let has_children = self
            .parts
            .get(index + 1)
            .and_then(|next| next.heading.as_ref())
            .is_some_and(|next| next.level > heading.level);
        (!has_children).then(|| {
            let mut trail = self.trail_to(index);
            trail.pop();
            Piece {
                trail,
                range: heading.span.clone(),
                section: heading.span.clone(),
            }
        })
    }

    fn with_subsections(&self, index: usize) -> Piece {
        let level = |part: &Part<'_>| part.heading.as_ref().map_or(0, |heading| heading.level);
        let own = level(&self.parts[index]);
        let last = self.parts[index + 1..]
            .iter()
            .take_while(|part| level(part) > own)
            .last()
            .unwrap_or(&self.parts[index]);
        let from = self.parts[index].body.start;
        let text = &self.source[from..last.body.end];
        let start = from + leading_blank_lines(text);
        if start >= last.body.end
            && let Some(heading) = self.whole(index)
        {
            return heading;
        }
        let range = start..last.body.end;
        Piece {
            trail: self.trail_to(index),
            section: range.clone(),
            range,
        }
    }

    fn trail_to(&self, index: usize) -> Vec<String> {
        let part = &self.parts[index];
        let parents = part.parents.iter().map(|parent| &self.parts[*parent]);
        parents
            .chain([part])
            .filter_map(|part| part.heading.as_ref())
            .map(|heading| self.source[heading.text.clone()].to_owned())
            .collect()
    }

    fn divide_section(&self, part: &Part<'_>, limit: usize) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for (section, block) in &part.blocks {
            let introduction = ranges.pop_if(|last| self.leads_in(last));
            let room = introduction.as_ref().map_or(limit, |introduction| {
                limit.saturating_sub(self.size(introduction))
            });
            let mut parts = self.divide(*section, block, room).into_iter();
            if let (Some(introduction), Some(first)) = (introduction, parts.next()) {
                ranges.push(introduction.start..first.end);
            } else {
                parts = self.divide(*section, block, limit).into_iter();
            }
            for range in parts {
                if let Some(last) = ranges.last_mut() {
                    let is_short = self.size(last).min(self.size(&range)) < SHORT_PART;
                    let joined = last.start..range.end;
                    if is_short && !self.leads_in(&range) && self.size(&joined) <= limit {
                        *last = joined;
                        continue;
                    }
                }
                ranges.push(range);
            }
        }
        ranges
    }

    /// Whether the text announces what follows it, as in "The steps are:".
    fn leads_in(&self, range: &Range<usize>) -> bool {
        self.source[range.clone()].ends_with(':') && self.size(range) < SHORT_PART
    }

    /// Divides a block where a reader would pause, into parts within the limit where it can.
    fn divide(&self, section: Section<'_>, block: &Block, limit: usize) -> Vec<Range<usize>> {
        let whole = trimmed(self.source, section.resolve(block.span));
        if whole.is_empty() {
            return Vec::new();
        }
        if self.size(&whole) <= limit {
            return vec![whole];
        }
        let mut atoms = match &block.kind {
            BlockKind::Paragraph(content) => {
                let closed: Vec<Range<usize>> = content
                    .iter()
                    .filter(|inline| !is_plain(inline))
                    .map(|inline| section.resolve(inline.span))
                    .collect();
                sentences(self.source, whole.clone(), &closed)
            }
            BlockKind::List(list) => section
                .items(list)
                .flat_map(|(section, item)| {
                    let range = trimmed(self.source, section.resolve(item.span));
                    if self.size(&range) <= limit {
                        return vec![range];
                    }
                    self.divide_children(section, &item.children, range, limit)
                })
                .collect(),
            BlockKind::Quote(quote) => {
                self.divide_children(section, &quote.children, whole.clone(), limit)
            }
            BlockKind::FootnoteDefinition(note) => {
                self.divide_children(section, &note.children, whole.clone(), limit)
            }
            BlockKind::Conflict(conflict) => {
                self.divide_children(section, &conflict.children, whole.clone(), limit)
            }
            BlockKind::Table(table) => {
                let mut rows: Vec<Range<usize>> = table
                    .rows
                    .iter()
                    .map(|row| trimmed(self.source, section.resolve(row.span)))
                    .collect();
                if let Some(first) = rows.first_mut() {
                    first.start = whole.start;
                }
                rows
            }
            BlockKind::Heading(_)
            | BlockKind::ThematicBreak
            | BlockKind::Code(_)
            | BlockKind::Html(_)
            | BlockKind::Math(_)
            | BlockKind::Comment(_)
            | BlockKind::LinkDefinition(_) => Vec::new(),
        };
        atoms.retain(|atom| !atom.is_empty());
        let (Some(first), Some(last)) = (atoms.first().cloned(), atoms.last().cloned()) else {
            return vec![whole];
        };
        atoms[0].start = first.start.min(whole.start);
        let end = atoms.len() - 1;
        atoms[end].end = last.end.max(whole.end);
        self.pack(atoms, limit)
    }

    fn divide_children(
        &self,
        section: Section<'_>,
        children: &[Block],
        whole: Range<usize>,
        limit: usize,
    ) -> Vec<Range<usize>> {
        let mut ranges: Vec<Range<usize>> = children
            .iter()
            .flat_map(|child| self.divide(section, child, limit))
            .collect();
        match ranges.first_mut() {
            Some(first) => first.start = whole.start,
            None => ranges.push(whole),
        }
        ranges
    }

    fn pack(&self, atoms: Vec<Range<usize>>, limit: usize) -> Vec<Range<usize>> {
        let mut packed: Vec<Range<usize>> = Vec::new();
        for atom in atoms {
            match packed.last_mut() {
                Some(last) if self.size(&(last.start..atom.end)) <= limit => last.end = atom.end,
                _ => packed.push(atom),
            }
        }
        packed
    }

    fn size(&self, range: &Range<usize>) -> usize {
        estimate_tokens(&self.source[range.clone()])
    }
}

pub(super) const TRAIL_SEPARATOR: &str = " > ";

fn normalized(heading: &str) -> String {
    let words = heading.trim_start_matches(['#', ' ']).split_whitespace();
    words.collect::<Vec<_>>().join(" ").to_lowercase()
}

fn heading_text(source: &str, section: Section<'_>, heading: &markdown::Heading) -> Range<usize> {
    let content = heading.content.first().zip(heading.content.last());
    let Some((first, last)) = content else {
        let marker = match heading.markers {
            HeadingMarkers::Atx { opening, .. } => opening,
            HeadingMarkers::Setext { underline } => underline,
        };
        return trimmed(source, section.resolve(marker));
    };
    trimmed(
        source,
        section.resolve(first.span).start..section.resolve(last.span).end,
    )
}

fn is_plain(inline: &Inline) -> bool {
    matches!(
        inline.kind,
        InlineKind::Text
            | InlineKind::Escape
            | InlineKind::Entity
            | InlineKind::SoftBreak
            | InlineKind::HardBreak
    )
}

/// Takes in the indentation of the first line, which gives the text its meaning, and leaves out
/// the blanks at the end.
fn trimmed(source: &str, range: Range<usize>) -> Range<usize> {
    let end = range.start + source[range.clone()].trim_end().len();
    let before = &source[..range.start];
    let line = before.trim_end_matches([' ', '\t']);
    let starts_line = line.is_empty() || line.ends_with('\n');
    let start = if starts_line { line.len() } else { range.start };
    start..end.max(start)
}

fn leading_blank_lines(text: &str) -> usize {
    let blank = text.len() - text.trim_start().len();
    text[..blank].rfind('\n').map_or(0, |line| line + 1)
}
