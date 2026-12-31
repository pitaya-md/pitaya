use super::{
    Answer, Note,
    note::{Edits, moved},
};
use editor::{ChangeSet, Selection, Selections};
use markdown::{Block, BlockKind, Inline, InlineKind, Section, Span};
use rustc_hash::FxHashMap;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextStyle {
    Strong,
    Emphasis,
    Strikethrough,
    Highlight,
    Code,
    Math,
}

impl TextStyle {
    fn marker(self) -> &'static str {
        match self {
            Self::Strong => "**",
            Self::Emphasis => "*",
            Self::Strikethrough => "~~",
            Self::Highlight => "==",
            Self::Code => "`",
            Self::Math => "$",
        }
    }

    /// The markers of an inline that has this style.
    fn markers_of(self, inline: &Inline) -> Option<(Span, Span)> {
        match (self, &inline.kind) {
            (Self::Strong, InlineKind::Strong(styled))
            | (Self::Emphasis, InlineKind::Emphasis(styled))
            | (Self::Strikethrough, InlineKind::Strikethrough(styled))
            | (Self::Highlight, InlineKind::Highlight(styled)) => {
                Some((styled.opening, styled.closing))
            }
            (Self::Code, InlineKind::Code(code)) | (Self::Math, InlineKind::Math(code)) => {
                Some((code.opening, code.closing))
            }
            _ => None,
        }
    }

    /// Whether the characters around a caret are the markers of this style with nothing in them.
    fn is_pair(self, before: &str, after: &str) -> bool {
        let Some(character) = self.marker().chars().next() else {
            return false;
        };
        let opening = before.len() - before.trim_end_matches(character).len();
        let closing = after.len() - after.trim_start_matches(character).len();
        opening == closing
            && match self {
                Self::Strong => matches!(opening, 2 | 3),
                Self::Emphasis => matches!(opening, 1 | 3),
                Self::Strikethrough | Self::Highlight => opening == 2,
                Self::Code | Self::Math => opening == 1,
            }
    }
}

/// Gives the selected text a style, or takes it away when all of the text has it. A caret changes
/// the word it is in, and between two words it gets a pair of markers to type in.
pub fn toggle_style(note: Note, selections: &Selections, style: TextStyle) -> Answer {
    let ranges: Vec<_> = selections
        .iter()
        .filter(|selection| !selection.is_caret())
        .flat_map(|selection| note.fields_in(selection.range()))
        .collect();
    let is_styled = !ranges.is_empty()
        && ranges
            .iter()
            .all(|(field, range)| field.is_styled(&note, field.inlines, range, style));
    let mut edits = Edits::new();
    for (field, range) in &ranges {
        if is_styled {
            field.remove(&note, range, style, &mut edits);
        } else {
            field.add(&note, range, style, &mut edits);
        }
    }
    let mut carets = FxHashMap::default();
    for caret in selections.iter().filter(Selection::is_caret) {
        let (mut caret_edits, moves) = note.toggle_at(caret.head, style);
        carets.insert(caret.head, moves);
        edits.append(&mut caret_edits);
    }
    let place = |changes: &ChangeSet| {
        selections.transform(|selection| {
            let moves = carets.get(&selection.head);
            match moves.filter(|_| selection.is_caret()) {
                Some(Caret::At(offset)) => moved(Selection::caret(*offset), changes),
                Some(Caret::Between(offset)) => {
                    let after = moved(Selection::caret(*offset), changes).head;
                    Selection::caret(after - style.marker().len())
                }
                _ => moved(selection, changes),
            }
        })
    };
    note.try_edit(edits, selections, place, |note, selections| {
        selections
            .iter()
            .filter(|selection| !selection.is_caret())
            .flat_map(|selection| note.fields_in(selection.range()))
            .all(|(field, range)| field.is_styled(note, field.inlines, &range, style) != is_styled)
    })
}

/// Where a caret goes when a style is toggled at it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Caret {
    /// It follows the text around it.
    Follows,
    At(usize),
    /// Between the two markers that are inserted there.
    Between(usize),
}

/// Inline Markdown that belongs together: a paragraph, a heading, a table cell or a callout title.
pub(super) struct Field<'a> {
    pub section: Section<'a>,
    pub inlines: &'a [Inline],
}

impl Note {
    /// Changes the text when the result is what `is_right` expects, and nothing otherwise. Markers
    /// do not work in every place, as in the middle of some words.
    pub(super) fn try_edit(
        self,
        edits: Edits,
        selections: &Selections,
        place: impl FnOnce(&ChangeSet) -> Selections,
        is_right: impl FnOnce(&Self, &Selections) -> bool,
    ) -> Answer {
        let mut edited = self.clone();
        if let Ok(changes) = edited.edit(edits) {
            let placed = place(&changes);
            if is_right(&edited, &placed) {
                return edited.finish(placed);
            }
        }
        self.finish(selections.clone())
    }

    /// The inline Markdown that `range` touches, with the part of the range that has text in it.
    pub(super) fn fields_in(&self, range: Range<usize>) -> Vec<(Field<'_>, Range<usize>)> {
        self.fields(range.clone())
            .into_iter()
            .filter_map(|field| {
                let covered = field.cover(field.inlines, &range)?;
                let text = &self.source()[covered.clone()];
                let start = covered.end - text.trim_start().len();
                let end = covered.start + text.trim_end().len();
                (start < end).then_some((field, start..end))
            })
            .collect()
    }

    fn fields(&self, range: Range<usize>) -> Vec<Field<'_>> {
        let mut fields = Vec::new();
        for section in self.document().sections_in(range.clone()) {
            for block in section.blocks() {
                add_fields(section, block, &range, &mut fields);
            }
        }
        fields
    }

    /// The field that a caret is in or at the edge of.
    pub(super) fn field_at(&self, offset: usize) -> Option<Field<'_>> {
        self.fields(offset..offset).into_iter().find(|field| {
            let range = field.range();
            range.start <= offset && offset <= range.end
        })
    }

    /// The word around a caret in text that can have markers.
    pub(super) fn word_at(&self, field: &Field, offset: usize) -> Option<Range<usize>> {
        let word = self.text().word_around(offset);
        let range = field.range();
        let is_word = self.source()[word.clone()].contains(char::is_alphanumeric);
        (is_word && range.start <= word.start && word.end <= range.end).then_some(word)
    }

    /// Whether a caret is where text is taken as it is, as in code.
    pub(super) fn is_verbatim_at(&self, offset: usize) -> bool {
        let in_frontmatter = self
            .document()
            .frontmatter()
            .is_some_and(|frontmatter| offset < frontmatter.range().end);
        let place = self.place(offset);
        let is_cell = || self.field_at(offset).is_some();
        in_frontmatter || place.is_verbatim() && !is_cell()
    }

    fn toggle_at(&self, offset: usize, style: TextStyle) -> (Edits, Caret) {
        let nothing = (Edits::new(), Caret::Follows);
        let marker = style.marker();
        let line = self.line(offset);
        let before = &self.source()[line.start..offset];
        let after = &self.source()[offset..line.end];
        let is_pair = style.is_pair(before, after);
        // At the start of a line some pairs are read as the start of a code block.
        let starts_block = self.place(offset).leaf.is_some_and(|(section, block)| {
            section.resolve(block.span).start + marker.len() == offset
        });
        if self.is_verbatim_at(offset) && !(is_pair && starts_block) {
            return nothing;
        }
        let offset = self.after_line_markers(offset);
        let field = self.field_at(offset);
        let styled = field.as_ref().and_then(|field| {
            field.innermost(field.inlines, offset, &|inline| {
                style.markers_of(inline).is_some()
            })
        });
        if let Some((field, inline)) = field.as_ref().zip(styled) {
            let Some((_, closing)) = style.markers_of(inline) else {
                return nothing;
            };
            let closing = field.section.resolve(closing);
            if offset == closing.start {
                return (Edits::new(), Caret::At(closing.end));
            }
            let mut edits = Edits::new();
            field.unwrap(self, inline, style, &mut edits);
            return (edits, Caret::Follows);
        }
        if is_pair {
            let len = marker.len();
            return (
                vec![(offset - len..offset + len, String::new())],
                Caret::Follows,
            );
        }
        if let Some(field) = &field {
            let is_opaque = |inline: &Inline| {
                !matches!(inline.kind, InlineKind::Text | InlineKind::SoftBreak)
                    && inline.kind.children().is_empty()
            };
            let opaque = field.innermost(field.inlines, offset, &is_opaque);
            let is_inside = opaque.is_some_and(|inline| {
                let range = field.section.resolve(inline.span);
                range.start < offset && offset < range.end
            });
            if is_inside {
                return nothing;
            }
            if let Some(word) = self.word_at(field, offset) {
                let mut edits = Edits::new();
                field.add(self, &word, style, &mut edits);
                return (edits, Caret::Follows);
            }
        }
        (
            vec![(offset..offset, marker.repeat(2))],
            Caret::Between(offset),
        )
    }
}

fn add_fields<'a>(
    section: Section<'a>,
    block: &'a Block,
    range: &Range<usize>,
    fields: &mut Vec<Field<'a>>,
) {
    let span = section.resolve(block.span);
    if span.end < range.start || range.end < span.start {
        return;
    }
    let mut add = |inlines: &'a [Inline]| {
        if !inlines.is_empty() {
            fields.push(Field { section, inlines });
        }
    };
    match &block.kind {
        BlockKind::Paragraph(content) => add(content),
        BlockKind::Heading(heading) => add(&heading.content),
        BlockKind::Table(table) => {
            for row in std::iter::once(&table.header).chain(&table.rows) {
                for cell in &row.cells {
                    add(&cell.content);
                }
            }
        }
        BlockKind::Quote(quote) => {
            if let Some(callout) = &quote.callout {
                add(&callout.title);
            }
        }
        _ => {}
    }
    for (section, child) in section.children(block) {
        add_fields(section, child, range, fields);
    }
}

impl<'a> Field<'a> {
    pub fn range(&self) -> Range<usize> {
        match (self.inlines.first(), self.inlines.last()) {
            (Some(first), Some(last)) => {
                self.section.resolve(first.span).start..self.section.resolve(last.span).end
            }
            _ => 0..0,
        }
    }

    /// The part of `range` that is in the text and not in the line breaks and the markers of the
    /// blocks around it.
    fn cover(&self, inlines: &[Inline], range: &Range<usize>) -> Option<Range<usize>> {
        let parts = inlines.iter().filter_map(|inline| {
            let span = self.section.resolve(inline.span);
            if matches!(inline.kind, InlineKind::SoftBreak | InlineKind::HardBreak) {
                return None;
            }
            let part = span.start.max(range.start)..span.end.min(range.end);
            if part.is_empty() {
                return None;
            }
            let children = inline.kind.children();
            let (Some(first), Some(last)) = (children.first(), children.last()) else {
                return Some(part);
            };
            let first = self.section.resolve(first.span).start;
            let last = self.section.resolve(last.span).end;
            if part.start < first || last < part.end {
                let inner = self.cover(children, range);
                let start = if part.start < first {
                    part.start
                } else {
                    inner.as_ref()?.start
                };
                let end = if last < part.end {
                    part.end
                } else {
                    inner.as_ref()?.end
                };
                return Some(start..end);
            }
            self.cover(children, range)
        });
        parts.reduce(|all, part| all.start..part.end)
    }

    /// The innermost inline around a caret, edges included, that `is_wanted` accepts.
    pub fn innermost(
        &self,
        inlines: &'a [Inline],
        offset: usize,
        is_wanted: &impl Fn(&Inline) -> bool,
    ) -> Option<&'a Inline> {
        inlines.iter().find_map(|inline| {
            let range = self.section.resolve(inline.span);
            if offset < range.start || range.end < offset {
                return None;
            }
            self.innermost(inline.kind.children(), offset, is_wanted)
                .or_else(|| is_wanted(inline).then_some(inline))
        })
    }

    /// Whether all text of `inlines` in `range` has a style.
    fn is_styled(
        &self,
        note: &Note,
        inlines: &[Inline],
        range: &Range<usize>,
        style: TextStyle,
    ) -> bool {
        inlines.iter().all(|inline| {
            let span = self.section.resolve(inline.span);
            let part = span.start.max(range.start)..span.end.min(range.end);
            if part.is_empty()
                || matches!(inline.kind, InlineKind::SoftBreak | InlineKind::HardBreak)
                || note.source()[part].trim().is_empty()
                || style.markers_of(inline).is_some()
            {
                return true;
            }
            let children = inline.kind.children();
            !children.is_empty() && self.is_styled(note, children, range, style)
        })
    }

    pub fn snapped(&self, range: Range<usize>) -> Range<usize> {
        self.snap(self.inlines, range, None)
    }

    /// Whether `range` touches an inline that `is_wanted` accepts.
    pub fn any_in(
        &self,
        inlines: &[Inline],
        range: &Range<usize>,
        is_wanted: &impl Fn(&Inline) -> bool,
    ) -> bool {
        inlines.iter().any(|inline| {
            let span = self.section.resolve(inline.span);
            span.start < range.end
                && range.start < span.end
                && (is_wanted(inline) || self.any_in(inline.kind.children(), range, is_wanted))
        })
    }

    /// Widens a range until every inline is inside it, around it or apart from it. Text with
    /// `style` that touches the range counts to it.
    fn snap(
        &self,
        inlines: &[Inline],
        range: Range<usize>,
        style: Option<TextStyle>,
    ) -> Range<usize> {
        for inline in inlines {
            let span = self.section.resolve(inline.span);
            let is_same = style.is_some_and(|style| style.markers_of(inline).is_some());
            let touches = if is_same {
                span.start <= range.end && range.start <= span.end
            } else {
                span.start < range.end && range.start < span.end
            };
            if !touches || range.start <= span.start && span.end <= range.end {
                continue;
            }
            let children = inline.kind.children();
            let content = children.first().zip(children.last()).map(|(first, last)| {
                self.section.resolve(first.span).start..self.section.resolve(last.span).end
            });
            let is_around = content
                .is_some_and(|content| content.start <= range.start && range.end <= content.end);
            if is_around && !is_same {
                return self.snap(children, range, style);
            }
            if is_same || inline.kind != InlineKind::Text {
                let wider = range.start.min(span.start)..range.end.max(span.end);
                return self.snap(self.inlines, wider, style);
            }
        }
        range
    }

    /// Widens a range that has all text of an inline to the markers of it.
    fn hug(&self, inlines: &[Inline], range: Range<usize>) -> Range<usize> {
        inlines.iter().fold(range, |range, inline| {
            let children = inline.kind.children();
            let Some((first, last)) = children.first().zip(children.last()) else {
                return range;
            };
            let range = self.hug(children, range);
            let first = self.section.resolve(first.span).start;
            let last = self.section.resolve(last.span).end;
            if range.start <= first && last <= range.end {
                let span = self.section.resolve(inline.span);
                range.start.min(span.start)..range.end.max(span.end)
            } else {
                range
            }
        })
    }

    /// The inlines with a style that are inside `range` or reach into it.
    fn styled_in(
        &self,
        inlines: &'a [Inline],
        range: &Range<usize>,
        style: TextStyle,
    ) -> Vec<&'a Inline> {
        let mut found = Vec::new();
        for inline in inlines {
            let span = self.section.resolve(inline.span);
            if span.end <= range.start || range.end <= span.start {
                continue;
            }
            if style.markers_of(inline).is_some() {
                found.push(inline);
            }
            found.extend(self.styled_in(inline.kind.children(), range, style));
        }
        found
    }

    fn add(&self, note: &Note, range: &Range<usize>, style: TextStyle, edits: &mut Edits) {
        let range = self.snap(self.inlines, range.clone(), Some(style));
        let mut unwrapped = Edits::new();
        for inline in self.styled_in(self.inlines, &range, style) {
            self.unwrap(note, inline, style, &mut unwrapped);
        }
        let (mut opening, mut closing) = (style.marker().to_owned(), style.marker().to_owned());
        if style == TextStyle::Code {
            let mut text = note.source()[range.clone()].to_owned();
            for (removed, _) in unwrapped.iter().rev() {
                text.replace_range(removed.start - range.start..removed.end - range.start, "");
            }
            let fence = "`".repeat(longest_run(&text, '`') + 1);
            let is_padded = text.starts_with('`') || text.ends_with('`');
            let padding = if is_padded { " " } else { "" };
            opening = fence.clone() + padding;
            closing = padding.to_owned() + &fence;
        }
        edits.push((range.start..range.start, opening));
        edits.append(&mut unwrapped);
        edits.push((range.end..range.end, closing));
    }

    fn remove(&self, note: &Note, range: &Range<usize>, style: TextStyle, edits: &mut Edits) {
        for inline in self.styled_in(self.inlines, range, style) {
            let Some((opening, closing)) = style.markers_of(inline) else {
                continue;
            };
            let opening = self.section.resolve(opening);
            let closing = self.section.resolve(closing);
            let children = inline.kind.children();
            if children.is_empty() {
                self.unwrap(note, inline, style, edits);
                continue;
            }
            let taken = range.start.max(opening.end)..range.end.min(closing.start);
            let taken = taken.start.min(taken.end)..taken.end;
            let taken = self.hug(children, self.snap(children, taken, None));
            let before = note.source()[opening.end..taken.start].trim_end();
            let after = note.source()[taken.end..closing.start].trim_start();
            if before.is_empty() {
                edits.push((opening.clone(), String::new()));
            } else {
                let end = opening.end + before.len();
                edits.push((end..end, note.source()[closing.clone()].to_owned()));
            }
            if after.is_empty() {
                edits.push((closing, String::new()));
            } else {
                let start = closing.start - after.len();
                edits.push((start..start, note.source()[opening].to_owned()));
            }
        }
    }

    /// Takes the markers of an inline away.
    fn unwrap(&self, note: &Note, inline: &Inline, style: TextStyle, edits: &mut Edits) {
        let Some((opening, closing)) = style.markers_of(inline) else {
            return;
        };
        let mut opening = self.section.resolve(opening);
        let mut closing = self.section.resolve(closing);
        if style == TextStyle::Code {
            let code = &note.source()[opening.end..closing.start];
            let inner = code
                .strip_prefix(' ')
                .and_then(|code| code.strip_suffix(' '));
            if inner.is_some_and(|code| code.starts_with('`') || code.ends_with('`')) {
                opening.end += 1;
                closing.start -= 1;
            }
        }
        edits.push((opening, String::new()));
        edits.push((closing, String::new()));
    }
}

fn longest_run(text: &str, character: char) -> usize {
    text.split(|other| other != character)
        .map(str::len)
        .max()
        .unwrap_or_default()
}
