//! Where a line is in the block structure of a note.

use super::note::{Edits, Note};
use markdown::{
    Block, BlockKind, FootnoteDefinition, List, ListItem, ListKind, Quote, Section, Span,
};
use std::ops::Range;

/// The columns that a tab reaches to a multiple of.
const TAB_STOP: usize = 4;
/// Blanks after a list marker beyond which they belong to the text.
const MAX_MARKER_GAP: usize = 4;
/// How far the content of a footnote is indented.
const FOOTNOTE_INDENT: usize = 4;
/// The most digits that a list number can have, all of them nine.
const LAST_NUMBER: u32 = 999_999_999;

#[derive(Clone, Copy)]
pub(super) enum Container<'a> {
    Quote(&'a Quote),
    Item {
        list: &'a List,
        /// The section that the spans of the list are relative to.
        list_section: Section<'a>,
        item: &'a ListItem,
        index: usize,
    },
    Footnote(&'a FootnoteDefinition),
}

/// A quote, a list item or a footnote with the section that its spans are relative to.
#[derive(Clone, Copy)]
pub(super) struct Level<'a> {
    pub section: Section<'a>,
    pub container: Container<'a>,
}

/// The containers around a line, outer ones first, and the block in the innermost one.
#[derive(Default)]
pub(super) struct Place<'a> {
    pub levels: Vec<Level<'a>>,
    pub leaf: Option<(Section<'a>, &'a Block)>,
}

impl Level<'_> {
    pub fn resolve(&self, span: Span) -> Range<usize> {
        self.section.resolve(span)
    }

    /// Where the first marker of the container is.
    pub fn marker(&self) -> Range<usize> {
        match self.container {
            Container::Quote(quote) => quote
                .markers
                .first()
                .map_or(0..0, |marker| self.resolve(*marker)),
            Container::Item { item, .. } => self.resolve(item.marker),
            Container::Footnote(footnote) => self.resolve(footnote.marker),
        }
    }

    pub fn is_item(&self) -> bool {
        matches!(self.container, Container::Item { .. })
    }
}

impl Place<'_> {
    /// The index of the innermost list item.
    pub fn innermost_item(&self) -> Option<usize> {
        self.levels.iter().rposition(Level::is_item)
    }

    /// Whether the block takes its text as it is, without inline Markdown.
    pub fn is_verbatim(&self) -> bool {
        self.leaf.is_some_and(|(_, block)| {
            matches!(
                block.kind,
                BlockKind::Code(_)
                    | BlockKind::Math(_)
                    | BlockKind::Html(_)
                    | BlockKind::Comment(_)
                    | BlockKind::Table(_)
            )
        })
    }
}

fn touches(range: &Range<usize>, line: &Range<usize>) -> bool {
    range.start <= line.end && line.start <= range.end
}

/// The levels that a block opens around `line`. A list opens the level of its item.
pub(super) fn level_at<'a>(
    section: Section<'a>,
    block: &'a Block,
    line: &Range<usize>,
) -> Option<Level<'a>> {
    match &block.kind {
        BlockKind::Quote(quote) => Some(Level {
            section,
            container: Container::Quote(quote),
        }),
        BlockKind::FootnoteDefinition(footnote) => Some(Level {
            section,
            container: Container::Footnote(footnote),
        }),
        BlockKind::List(list) => items(section, list)
            .take_while(|level| level.marker().start <= line.end)
            .filter(|level| match level.container {
                Container::Item { item, .. } => touches(&level.resolve(item.span), line),
                _ => false,
            })
            .last(),
        _ => None,
    }
}

pub(super) fn items<'a>(
    list_section: Section<'a>,
    list: &'a List,
) -> impl Iterator<Item = Level<'a>> {
    list_section
        .items(list)
        .enumerate()
        .map(move |(index, (section, item))| Level {
            section,
            container: Container::Item {
                list,
                list_section,
                item,
                index,
            },
        })
}

pub(super) fn children<'a>(level: &Level<'a>) -> &'a [Block] {
    match level.container {
        Container::Quote(quote) => &quote.children,
        Container::Item { item, .. } => &item.children,
        Container::Footnote(footnote) => &footnote.children,
    }
}

impl Note {
    /// The containers around the line of `offset`, and the block in them that the line is part of.
    pub(super) fn place(&self, offset: usize) -> Place<'_> {
        let line = self.line(offset);
        let mut place = Place::default();
        let mut last = self
            .document()
            .sections_in(line.clone())
            .flat_map(|section| {
                let blocks = section.blocks().iter().flat_map(Block::parts);
                blocks.map(move |block| (section, block))
            })
            .filter(|(section, block)| touches(&section.resolve(block.span), &line))
            .last();
        while let Some((section, block)) = last {
            let Some(level) = level_at(section, block, &line) else {
                place.leaf = Some((section, block));
                return place;
            };
            place.levels.push(level);
            last = children(&level)
                .iter()
                .rfind(|child| touches(&level.resolve(child.span), &line))
                .map(|child| (level.section, child));
        }
        place
    }

    /// What stands before the last of `levels` on its first line, with blanks for the markers of
    /// the containers around it. Another line that starts with it is in the same containers.
    pub(super) fn prefix(&self, levels: &[Level]) -> String {
        let Some((last, outer)) = levels.split_last() else {
            return String::new();
        };
        let end = last.marker().start;
        let mut from = self.line(end).start;
        let mut prefix = String::new();
        for level in outer {
            let marker = level.marker();
            let width = match level.container {
                Container::Quote(_) => continue,
                Container::Item { .. } => marker.len(),
                Container::Footnote(_) => FOOTNOTE_INDENT,
            };
            if marker.start < from {
                continue;
            }
            prefix.push_str(&self.source()[from..marker.start]);
            prefix.extend(std::iter::repeat_n(' ', width));
            from = marker.end;
            if matches!(level.container, Container::Footnote(_)) {
                from += blanks(&self.source()[from..end]);
            }
        }
        prefix.push_str(&self.source()[from..end]);
        prefix
    }

    /// What the next lines of the last of `levels` start with.
    pub(super) fn content_prefix(&self, levels: &[Level]) -> String {
        let mut prefix = self.prefix(levels);
        if let Some(level) = levels.last() {
            match level.container {
                Container::Quote(_) => prefix.push_str(&self.quote_marker(level)),
                Container::Item { .. } => prefix.push_str(&self.item_indentation(level)),
                Container::Footnote(_) => prefix.push_str(&" ".repeat(FOOTNOTE_INDENT)),
            }
        }
        prefix
    }

    pub(super) fn quote_marker(&self, level: &Level) -> String {
        let marker = &self.source()[level.marker()];
        if marker.len() > 1 { marker } else { "> " }.to_owned()
    }

    /// The blanks between an item's marker and its text.
    pub(super) fn gap(&self, level: &Level) -> &str {
        let marker = level.marker();
        let line = self.line(marker.start);
        let rest = &self.source()[marker.end..line.end];
        let gap = &rest[..blanks(rest)];
        let start = columns(0, &self.source()[line.start..marker.end]);
        if gap.is_empty() || gap.len() == rest.len() || columns(start, gap) - start > MAX_MARKER_GAP
        {
            " "
        } else {
            gap
        }
    }

    /// Blanks as wide as the marker of an item, and the gap after it.
    fn item_indentation(&self, level: &Level) -> String {
        " ".repeat(level.marker().len()) + self.gap(level)
    }

    /// Where the text of an item starts, after its marker and its check box.
    pub(super) fn text_start(&self, level: &Level) -> usize {
        let Container::Item { item, .. } = level.container else {
            return level.marker().end;
        };
        let marker = level.marker();
        let line = self.line(marker.start);
        let end = item
            .task
            .map_or(marker.end, |task| level.resolve(task.span).end);
        end + blanks(&self.source()[end..line.end])
    }

    /// Moves an item to another indentation or gives it another marker. The lines below its first
    /// one follow.
    pub(super) fn rewrite_item(
        &self,
        levels: &[Level],
        new_prefix: &str,
        new_marker: &str,
        edits: &mut Edits,
    ) {
        let Some(level) = levels.last() else {
            return;
        };
        let Container::Item { item, .. } = level.container else {
            return;
        };
        let span = level.resolve(item.span);
        let marker = level.marker();
        let old_prefix = self.prefix(levels);
        let gap = self.gap(level);
        let old_content = old_prefix.clone() + &" ".repeat(marker.len()) + gap;
        let new_content = new_prefix.to_owned() + &" ".repeat(new_marker.len()) + gap;
        let first = self.line(span.start);
        if old_prefix != new_prefix {
            self.replace(first.start..marker.start, new_prefix, edits);
        }
        self.replace(marker, new_marker, edits);
        if old_content == new_content {
            return;
        }
        let rows = self.text().row_at(first.start) + 1..self.text().row_at(span.end) + 1;
        for line in rows.map(|row| self.text().line_range(row)) {
            let text = &self.source()[line.clone()];
            if text.trim().is_empty() {
                continue;
            }
            if text.starts_with(&old_content) {
                let old = line.start..line.start + old_content.len();
                self.replace(old, &new_content, edits);
            } else if let Some(rest) = text.strip_prefix(&old_prefix) {
                let indentation = &rest[..blanks(rest)];
                let is_inside = |prefix: &str, content: &str| {
                    let start = columns(0, prefix);
                    columns(start, indentation) >= columns(0, content)
                };
                let was_inside = is_inside(&old_prefix, &old_content);
                if was_inside && !is_inside(new_prefix, &new_content) {
                    let end = line.start + old_prefix.len() + indentation.len();
                    self.replace(line.start..end, &new_content, edits);
                } else {
                    let end = line.start + old_prefix.len();
                    self.replace(line.start..end, new_prefix, edits);
                }
            }
        }
    }

    /// Replaces only what differs, so that carets in the rest stay where they are.
    pub(super) fn replace(&self, range: Range<usize>, new: &str, edits: &mut Edits) {
        let old = &self.source()[range.clone()];
        let same_len = |pairs: &mut dyn Iterator<Item = (char, char)>| {
            pairs
                .take_while(|(old, new)| old == new)
                .map(|(old, _)| old.len_utf8())
                .sum::<usize>()
        };
        let start = same_len(&mut old.chars().zip(new.chars()));
        let (old, new) = (&old[start..], &new[start..]);
        let end = same_len(&mut old.chars().rev().zip(new.chars().rev()));
        if old.len() + new.len() > end * 2 {
            edits.push((
                range.start + start..range.end - end,
                new[..new.len() - end].to_owned(),
            ));
        }
    }
}

/// The length of the blanks that `text` starts with.
pub(super) fn blanks(text: &str) -> usize {
    text.len() - text.trim_start_matches([' ', '\t']).len()
}

/// The column after `text` when it starts at `column`.
pub(super) fn columns(column: usize, text: &str) -> usize {
    text.chars()
        .fold(column, |column, character| match character {
            '\t' => column + TAB_STOP - column % TAB_STOP,
            _ => column + 1,
        })
}

/// The markers of a list, one after the other.
#[derive(Clone, Debug)]
pub(super) enum Markers {
    Bullet(String),
    Numbers {
        next: u32,
        step: u32,
        delimiter: char,
    },
}

impl Markers {
    /// The markers of `list` from its first item on. A list whose first two numbers are equal has
    /// the same number everywhere.
    pub fn of(note: &Note, section: Section, list: &List) -> Option<Self> {
        let mut levels = items(section, list).map(|level| note.source()[level.marker()].to_owned());
        let first = levels.next()?;
        if list.kind == ListKind::Bullet {
            return Some(Self::Bullet(first));
        }
        let step = u32::from(levels.next().is_none_or(|second| second != first));
        Some(Self::Numbers {
            next: number(&first),
            step,
            delimiter: first.chars().next_back()?,
        })
    }

    /// The markers of a new list with items like the one marked `marker`.
    pub fn starting_like(marker: &str) -> Self {
        match marker.chars().next_back() {
            Some(delimiter @ ('.' | ')')) => Self::Numbers {
                next: 1,
                step: 1,
                delimiter,
            },
            _ => Self::Bullet(marker.to_owned()),
        }
    }

    pub fn skip(mut self, count: usize) -> Self {
        if let Self::Numbers { next, step, .. } = &mut self {
            let count = u32::try_from(count).unwrap_or(LAST_NUMBER);
            *next = next.saturating_add(step.saturating_mul(count));
        }
        self
    }

    pub fn next(&mut self) -> String {
        match self {
            Self::Bullet(marker) => marker.clone(),
            Self::Numbers {
                next,
                step,
                delimiter,
            } => {
                let number = (*next).min(LAST_NUMBER);
                *next = number + *step;
                format!("{number}{delimiter}")
            }
        }
    }
}

fn number(marker: &str) -> u32 {
    marker
        .trim_end_matches(['.', ')'])
        .parse()
        .unwrap_or_default()
}
