//! Text and what is placed among it: collapsing white space, breaking lines, and aligning what is
//! on a line.

use std::{ops::Range, rc::Rc};

use icu_segmenter::LineSegmenter;
use plugin_host::dom::NodeId;

use crate::{
    area::Area,
    boxes::BoxId,
    style::{
        BoxStyle, TextAlign, TextStyle, TextTransform, VerticalAlign, resolve_length,
        resolve_length_percentage,
    },
    text::TextMeasurer,
};

/// Stands for a box among the text.
const ATOM: char = '\u{fffc}';
const TAB: &str = "    ";
const ELLIPSIS: &str = "\u{2026}";

/// Text of one style.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub(crate) range: Range<usize>,
    pub(crate) style: Rc<BoxStyle>,
    /// The element that the text is in, for what the user points at.
    pub(crate) node: NodeId,
    /// The innermost inline element around the text.
    element: Option<usize>,
}

/// An element that flows with the text, such as `<a>` or `<span>`.
#[derive(Clone, Debug)]
pub(crate) struct InlineElement {
    pub(crate) node: NodeId,
    pub(crate) style: Rc<BoxStyle>,
    parent: Option<usize>,
}

impl InlineElement {
    /// Whether it takes space on a line without any text.
    fn has_width(&self) -> bool {
        let layout = &self.style.layout;
        let margins = [layout.margin.left, layout.margin.right];
        let inner = [
            layout.border.left,
            layout.border.right,
            layout.padding.left,
            layout.padding.right,
        ];
        let mut lengths = margins.into_iter().chain(inner.map(Into::into));
        lengths.any(|length| resolve_length_percentage(length, 1.0) != 0.0)
    }
}

#[derive(Clone, Copy, Debug)]
struct Edge {
    offset: usize,
    element: usize,
    is_start: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Atom {
    pub(crate) offset: usize,
    pub(crate) id: BoxId,
    element: Option<usize>,
}

/// The size of a box among the text with its margins, and how much of that is above the baseline.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AtomSize {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) ascent: f32,
}

/// The text between two places where a line can break.
#[derive(Clone, Debug)]
struct Word {
    range: Range<usize>,
    width: f32,
    /// The white space at the end, which takes no space at the end of a line.
    space: f32,
    atoms: Range<usize>,
    ends_line: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FragmentKind {
    Text(Range<usize>),
    Ellipsis,
    /// Which of the atoms it is.
    Atom(usize),
}

#[derive(Clone, Debug)]
pub(crate) struct Fragment {
    pub(crate) kind: FragmentKind,
    /// The piece whose style and node it has. Atoms have their own.
    pub(crate) piece: usize,
    pub(crate) x: f32,
    pub(crate) width: f32,
    /// The baseline of the text or the top of the atom, from the top of the content.
    pub(crate) y: f32,
}

/// The part of an inline element that is on one line, with its padding and border.
#[derive(Clone, Debug)]
pub(crate) struct ElementPart {
    pub(crate) element: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) has_start: bool,
    pub(crate) has_end: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Line {
    pub(crate) range: Range<usize>,
    pub(crate) top: f32,
    pub(crate) height: f32,
    pub(crate) baseline: f32,
    pub(crate) fragments: Vec<Fragment>,
    pub(crate) parts: Vec<ElementPart>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct InlineContent {
    pub(crate) text: String,
    pub(crate) pieces: Vec<Piece>,
    pub(crate) elements: Vec<InlineElement>,
    edges: Vec<Edge>,
    pub(crate) atoms: Vec<Atom>,
    /// Boxes out of the flow, with the place where they would have been.
    pub(crate) floating: Vec<(usize, BoxId)>,
    /// Where `<wbr>` allows a break.
    break_offsets: Vec<usize>,
    words: Option<Vec<Word>>,
    pub(crate) lines: Vec<Line>,
}

/// The space that lines take.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Placed {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

/// The width that lines have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum LineWidth {
    Definite(f32),
    /// Break wherever that is possible.
    Min,
    /// Break only where the text says so.
    Max,
}

impl InlineContent {
    /// Whether there is nothing to see in it, so that it makes no line.
    pub(crate) fn is_blank(&self) -> bool {
        self.atoms.is_empty()
            && self.text.trim_matches([' ', '\n']).is_empty()
            && !self.elements.iter().any(InlineElement::has_width)
            && !self
                .pieces
                .iter()
                .any(|piece| !piece.style.text.white_space.collapses)
    }

    /// What a part of the text covers, from the top left corner of the text.
    pub(crate) fn area(&self, range: &Range<usize>) -> Option<Area> {
        let first = self
            .lines
            .partition_point(|line| line.range.end <= range.start);
        let lines = self.lines[first..]
            .iter()
            .take_while(|line| line.range.start < range.end);
        let areas = lines.flat_map(|line| {
            let fragments = line.fragments.iter().filter(|fragment| {
                matches!(&fragment.kind, FragmentKind::Text(text)
                    if text.start < range.end && range.start < text.end)
            });
            fragments.map(|fragment| Area::new(fragment.x, line.top, fragment.width, line.height))
        });
        areas.reduce(Area::union)
    }

    /// The top of the line at a place in the text, and how far along the line that is.
    pub(crate) fn position(&self, offset: usize) -> (f32, f32) {
        let line = self
            .lines
            .iter()
            .find(|line| offset <= line.range.end)
            .or(self.lines.last());
        let Some(line) = line else {
            return (0.0, 0.0);
        };
        let before = line.fragments.iter().rev().find(|fragment| {
            let start = match &fragment.kind {
                FragmentKind::Text(range) => range.start,
                FragmentKind::Atom(atom) => self.atoms[*atom].offset,
                FragmentKind::Ellipsis => return false,
            };
            start < offset
        });
        let x = match before {
            Some(fragment) => fragment.x + fragment.width,
            None => line.fragments.first().map_or(0.0, |first| first.x),
        };
        (x, line.top)
    }

    fn edge_width(&self, edge: &Edge, basis: f32) -> f32 {
        let layout = &self.elements[edge.element].style.layout;
        let (margin, border, padding) = if edge.is_start {
            (layout.margin.left, layout.border.left, layout.padding.left)
        } else {
            (
                layout.margin.right,
                layout.border.right,
                layout.padding.right,
            )
        };
        resolve_length_percentage(margin, basis)
            + resolve_length_percentage(border.into(), basis)
            + resolve_length_percentage(padding.into(), basis)
    }

    fn pieces_in(&self, range: &Range<usize>) -> impl Iterator<Item = (usize, Range<usize>)> {
        let range = range.clone();
        let first = self
            .pieces
            .partition_point(|piece| piece.range.end <= range.start);
        self.pieces[first..]
            .iter()
            .enumerate()
            .take_while({
                let end = range.end;
                move |(_, piece)| piece.range.start < end
            })
            .map(move |(index, piece)| {
                let start = piece.range.start.max(range.start);
                (first + index, start..piece.range.end.min(range.end))
            })
    }

    fn break_offsets(&self) -> Vec<(usize, bool)> {
        let mut offsets: Vec<(usize, bool)> = Vec::new();
        let mut extra = self.break_offsets.iter().copied().peekable();
        let mut piece = 0;
        let mut push = |offset: usize| {
            if offset == 0 || offsets.last().is_some_and(|(last, _)| *last >= offset) {
                return;
            }
            let ends_line = self.text[..offset].ends_with('\n');
            while piece + 1 < self.pieces.len() && self.pieces[piece].range.end < offset {
                piece += 1;
            }
            let wraps = self
                .pieces
                .get(piece)
                .is_none_or(|piece| piece.style.text.white_space.wraps);
            if ends_line || wraps || offset == self.text.len() {
                offsets.push((offset, ends_line));
            }
        };
        let breaks_anywhere = self
            .pieces
            .iter()
            .any(|piece| piece.style.text.breaks_anywhere);
        if breaks_anywhere {
            for (index, character) in self.text.char_indices() {
                push(index + character.len_utf8());
            }
        } else {
            let segmenter = LineSegmenter::new_for_non_complex_scripts(Default::default());
            for offset in segmenter.segment_str(&self.text) {
                while let Some(extra) = extra.next_if(|extra| *extra < offset) {
                    push(extra);
                }
                push(offset);
            }
        }
        push(self.text.len());
        offsets
    }

    fn measure_words(&mut self, text: &mut TextMeasurer<'_>) {
        if self.words.is_some() {
            return;
        }
        let mut words = Vec::new();
        let mut start = 0;
        let mut atom = 0;
        for (end, ends_line) in self.break_offsets() {
            let range = start..end;
            let content = self.text[range.clone()].trim_end_matches([' ', '\n']);
            let content_end = start + content.len();
            let measure = |range: &Range<usize>, text: &mut TextMeasurer<'_>| -> f32 {
                self.pieces_in(range)
                    .map(|(piece, part)| {
                        let part = &self.text[part];
                        let style = &self.pieces[piece].style.text;
                        part.split(ATOM)
                            .map(|part| part.trim_end_matches('\n'))
                            .filter(|part| !part.is_empty())
                            .map(|part| text.width(style, part))
                            .sum::<f32>()
                    })
                    .sum()
            };
            let first_atom = atom;
            while self.atoms.get(atom).is_some_and(|atom| atom.offset < end) {
                atom += 1;
            }
            words.push(Word {
                width: measure(&(start..content_end), text),
                space: measure(&(content_end..end), text),
                range,
                atoms: first_atom..atom,
                ends_line,
            });
            start = end;
        }
        self.words = Some(words);
    }

    /// Breaks the text into lines. The answer has the range and the width of each.
    fn break_lines(
        &self,
        width: LineWidth,
        basis: f32,
        indent: f32,
        atoms: &[AtomSize],
        text: &mut TextMeasurer<'_>,
    ) -> Vec<(Range<usize>, f32)> {
        let available = match width {
            LineWidth::Definite(width) => width,
            LineWidth::Min => 0.0,
            LineWidth::Max => f32::INFINITY,
        };
        let mut lines: Vec<(Range<usize>, f32)> = Vec::new();
        let mut start = 0;
        let mut x = indent;
        let mut pending_space = 0.0;
        let mut edges = self.edges.iter().peekable();
        let words = self.words.as_deref().unwrap_or_default();
        for (index, word) in words.iter().enumerate() {
            let is_last = index + 1 == words.len();
            let mut word_width = word.width;
            word_width += atoms[word.atoms.clone()]
                .iter()
                .map(|atom| atom.width)
                .sum::<f32>();
            let belongs = |edge: &&Edge| {
                is_last
                    || edge.offset < word.range.end
                    || (!edge.is_start && edge.offset == word.range.end)
            };
            while let Some(edge) = edges.next_if(belongs) {
                word_width += self.edge_width(edge, basis);
            }
            let is_start = word.range.start == start;
            // Widths are sums of floating point numbers, so that text can seem too wide for the
            // very width that was measured for it.
            if !is_start && x + pending_space + word_width > available + 0.01 {
                lines.push((start..word.range.start, x));
                start = word.range.start;
                x = 0.0;
                pending_space = 0.0;
            }
            if word_width > available - x && width != LineWidth::Min {
                self.break_word(word, available, &mut start, &mut x, &mut lines, text);
                if start > word.range.start {
                    word_width = self
                        .pieces_in(&(start..word.range.end))
                        .map(|(piece, part)| {
                            let part = self.text[part].trim_end_matches([' ', '\n', ATOM]);
                            text.width(&self.pieces[piece].style.text, part)
                        })
                        .sum();
                }
            }
            x += pending_space + word_width;
            pending_space = word.space;
            if word.ends_line {
                lines.push((start..word.range.end, x));
                start = word.range.end;
                x = 0.0;
                pending_space = 0.0;
            }
        }
        if start < self.text.len() || lines.is_empty() {
            lines.push((start..self.text.len(), x));
        }
        lines
    }

    /// Breaks a word that is wider than a whole line, if its style allows that.
    fn break_word(
        &self,
        word: &Word,
        available: f32,
        start: &mut usize,
        x: &mut f32,
        lines: &mut Vec<(Range<usize>, f32)>,
        text: &mut TextMeasurer<'_>,
    ) {
        if !word.atoms.is_empty() || !available.is_finite() {
            return;
        }
        for (piece, part) in self.pieces_in(&word.range) {
            let style = &self.pieces[piece].style.text;
            if !style.breaks_words {
                *x += text.width(style, &self.text[part]);
                continue;
            }
            let mut from = part.start;
            loop {
                let rest = self.text[from..part.end].trim_end_matches([' ', '\n']);
                let width = text.width(style, rest);
                if *x + width <= available + 0.01 || rest.is_empty() {
                    *x += width;
                    break;
                }
                let mut fitting = text.fit(style, rest, available - *x);
                if fitting == 0 && from == *start {
                    fitting = rest.chars().next().map_or(0, char::len_utf8);
                }
                if fitting >= rest.len() {
                    *x += width;
                    break;
                }
                let end = from + fitting;
                let width = text.width(style, &self.text[from..end]);
                lines.push((*start..end, *x + width));
                *start = end;
                *x = 0.0;
                from = end;
            }
        }
        // The caller adds what is left of the word.
        *x = 0.0;
    }

    /// The size that the text takes, without placing it.
    pub(crate) fn measure(
        &mut self,
        style: &BoxStyle,
        width: LineWidth,
        basis: f32,
        atoms: &[AtomSize],
        text: &mut TextMeasurer<'_>,
    ) -> f32 {
        self.measure_words(text);
        let indent = resolve_length(style.text.indent, basis);
        let lines = self.break_lines(width, basis, indent, atoms, text);
        lines
            .into_iter()
            .fold(0.0, |widest, (_, width)| widest.max(width))
    }

    /// Places everything in lines of a width. The lines count from the top of the content.
    pub(crate) fn place(
        &mut self,
        style: &BoxStyle,
        width: f32,
        atoms: &[AtomSize],
        text: &mut TextMeasurer<'_>,
    ) -> (Placed, Vec<Line>) {
        self.measure_words(text);
        let indent = resolve_length(style.text.indent, width);
        let mut lines = self.break_lines(LineWidth::Definite(width), width, indent, atoms, text);
        let mut is_cut = false;
        if let Some(limit) = style.line_clamp
            && lines.len() > limit
        {
            lines.truncate(limit);
            is_cut = true;
        }
        let mut placed = Vec::with_capacity(lines.len());
        let mut placement = Placement {
            content: self,
            style,
            atoms,
            basis: width,
            edge: 0,
            open: Vec::new(),
            text,
        };
        let mut size = Placed::default();
        let count = lines.len();
        for (index, (range, line_width)) in lines.into_iter().enumerate() {
            let is_last = index + 1 == count;
            let indent = if index == 0 { indent } else { 0.0 };
            let mut line = placement.line(range, indent, size.height, is_last);
            let has_ellipsis =
                (is_cut && is_last) || (style.has_ellipsis && line_width > width + 0.5);
            if has_ellipsis {
                placement.cut(&mut line, width, is_cut);
            }
            let free = width - line_width;
            let shift = match style.text.align {
                TextAlign::Start => 0.0,
                TextAlign::Center => (free / 2.0).max(0.0),
                TextAlign::End => free.max(0.0),
            };
            if shift > 0.0 {
                let fragments = line.fragments.iter_mut().map(|fragment| &mut fragment.x);
                let parts = line.parts.iter_mut().map(|part| &mut part.x);
                fragments.chain(parts).for_each(|x| *x += shift);
            }
            size.width = size.width.max(line_width);
            size.height += line.height;
            placed.push(line);
        }
        (size, placed)
    }
}

struct OpenPart {
    element: usize,
    x: f32,
    has_start: bool,
}

struct Placement<'a, 'b> {
    content: &'a InlineContent,
    style: &'a BoxStyle,
    atoms: &'a [AtomSize],
    basis: f32,
    edge: usize,
    open: Vec<OpenPart>,
    text: &'a mut TextMeasurer<'b>,
}

/// How far a line reaches up and down from its baseline.
#[derive(Clone, Copy)]
struct Extent {
    above: f32,
    below: f32,
}

impl Extent {
    fn include(&mut self, above: f32, below: f32) {
        self.above = self.above.max(above);
        self.below = self.below.max(below);
    }
}

impl Placement<'_, '_> {
    /// How far up from the baseline of the line the baseline of an element is.
    fn rise(&mut self, element: Option<usize>) -> f32 {
        let content = self.content;
        let mut rise = 0.0;
        let mut next = element;
        while let Some(index) = next {
            let element = &content.elements[index];
            let around = element.parent.map_or(&*self.style.text, |parent| {
                &content.elements[parent].style.text
            });
            rise += self.own_rise(&element.style, around);
            next = element.parent;
        }
        rise
    }

    fn own_rise(&mut self, style: &BoxStyle, around: &TextStyle) -> f32 {
        match style.vertical_align {
            VerticalAlign::Sub => -around.font_size * 0.2,
            VerticalAlign::Super => around.font_size / 3.0,
            VerticalAlign::Raised(length) => {
                let metrics = self.text.metrics(&style.text);
                resolve_length(length, crate::text::line_height(&style.text, metrics))
            }
            VerticalAlign::Middle => {
                let (around, own) = (self.text.metrics(around), self.text.metrics(&style.text));
                around.x_height / 2.0 - (own.ascent - own.descent) / 2.0
            }
            VerticalAlign::TextTop => {
                let own = self.text.metrics(&style.text).ascent;
                self.text.metrics(around).ascent - own
            }
            VerticalAlign::TextBottom => {
                let own = self.text.metrics(&style.text).descent;
                own - self.text.metrics(around).descent
            }
            VerticalAlign::Baseline | VerticalAlign::Top | VerticalAlign::Bottom => 0.0,
        }
    }

    fn follow_edges(&mut self, until: usize, is_end: bool, x: &mut f32, line: &mut Line) {
        let content = self.content;
        while let Some(edge) = content.edges.get(self.edge) {
            let is_reached =
                edge.offset < until || (edge.offset == until && (is_end || !edge.is_start));
            if !is_reached {
                return;
            }
            self.edge += 1;
            let layout = &content.elements[edge.element].style.layout;
            let width = content.edge_width(edge, self.basis);
            if edge.is_start {
                let margin = resolve_length_percentage(layout.margin.left, self.basis);
                self.open.push(OpenPart {
                    element: edge.element,
                    x: *x + margin,
                    has_start: true,
                });
                *x += width;
            } else {
                *x += width;
                if let Some(open) = self.open.pop() {
                    let margin = resolve_length_percentage(layout.margin.right, self.basis);
                    let part = self.part(&open, *x - margin, true);
                    line.parts.push(part);
                }
            }
        }
    }

    /// The vertical place follows when the baseline of the line is known.
    fn part(&mut self, open: &OpenPart, end: f32, has_end: bool) -> ElementPart {
        ElementPart {
            element: open.element,
            x: open.x,
            y: 0.0,
            width: end - open.x,
            height: 0.0,
            has_start: open.has_start,
            has_end,
        }
    }

    fn line(&mut self, range: Range<usize>, indent: f32, top: f32, is_last: bool) -> Line {
        let content = self.content;
        let (above, below) = self.text.metrics(&self.style.text).extent(&self.style.text);
        let mut extent = Extent { above, below };
        let mut line = Line {
            range: range.clone(),
            top,
            height: 0.0,
            baseline: 0.0,
            fragments: Vec::new(),
            parts: Vec::new(),
        };
        let mut x = indent;
        for open in &mut self.open {
            open.x = 0.0;
            open.has_start = false;
        }
        let mut atom = content
            .atoms
            .partition_point(|atom| atom.offset < range.start);
        // Atoms at the top or the bottom of the line, which wait for its height.
        let mut waiting = Vec::new();
        for (piece_index, part) in content.pieces_in(&range) {
            self.follow_edges(part.start, false, &mut x, &mut line);
            let piece = &content.pieces[piece_index];
            if content.text[part.clone()].starts_with(ATOM) {
                self.follow_edges(part.start, true, &mut x, &mut line);
                let size = self.atoms[atom];
                let element = content.atoms[atom].element;
                let around = element.map_or(&*self.style.text, |element| {
                    &content.elements[element].style.text
                });
                let rise = self.rise(element);
                let baseline = match piece.style.vertical_align {
                    VerticalAlign::Top | VerticalAlign::Bottom => {
                        waiting.push((line.fragments.len(), size.height));
                        0.0
                    }
                    VerticalAlign::Middle => {
                        let middle = self.text.metrics(around).x_height / 2.0;
                        rise + middle + size.height / 2.0
                    }
                    VerticalAlign::TextTop => rise + self.text.metrics(around).ascent,
                    VerticalAlign::TextBottom => {
                        rise + size.height - self.text.metrics(around).descent
                    }
                    _ => rise + self.own_rise(&piece.style, around) + size.ascent,
                };
                if waiting
                    .last()
                    .is_none_or(|(last, _)| *last != line.fragments.len())
                {
                    extent.include(baseline, size.height - baseline);
                }
                line.fragments.push(Fragment {
                    kind: FragmentKind::Atom(atom),
                    piece: piece_index,
                    x,
                    width: size.width,
                    y: -baseline,
                });
                x += size.width;
                atom += 1;
                continue;
            }
            // Between two edges inside of one piece there is nothing, because pieces end where
            // elements do.
            self.follow_edges(part.start, true, &mut x, &mut line);
            let style = &piece.style.text;
            let mut shown = part.clone();
            let is_at_end = part.end == range.end;
            if is_at_end {
                let visible = content.text[part.clone()].trim_end_matches('\n');
                let visible = if style.white_space.wraps {
                    visible.trim_end_matches(' ')
                } else {
                    visible
                };
                shown.end = part.start + visible.len();
            }
            let width = self.text.width(style, &content.text[shown.clone()]);
            let rise = self.rise(piece.element);
            let (above, below) = self.text.metrics(style).extent(style);
            extent.include(above + rise, below - rise);
            if !shown.is_empty() {
                line.fragments.push(Fragment {
                    kind: FragmentKind::Text(shown),
                    piece: piece_index,
                    x,
                    width,
                    y: -rise,
                });
            }
            x += width;
        }
        self.follow_edges(range.end, is_last, &mut x, &mut line);
        for open in std::mem::take(&mut self.open) {
            let part = self.part(&open, x, false);
            line.parts.push(part);
            self.open.push(open);
        }
        for (_, height) in &waiting {
            let missing = height - (extent.above + extent.below);
            extent.below += missing.max(0.0);
        }
        line.height = extent.above + extent.below;
        line.baseline = top + extent.above;
        for fragment in &mut line.fragments {
            fragment.y += line.baseline;
        }
        for (index, height) in waiting {
            let fragment = &mut line.fragments[index];
            let is_top = content.pieces[fragment.piece].style.vertical_align == VerticalAlign::Top;
            fragment.y = if is_top {
                top
            } else {
                top + line.height - height
            };
        }
        for part in &mut line.parts {
            let style = &content.elements[part.element].style;
            let metrics = self.text.metrics(&style.text);
            let vertical = |length: taffy::LengthPercentage| {
                resolve_length_percentage(length.into(), self.basis)
            };
            let above = vertical(style.layout.padding.top) + vertical(style.layout.border.top);
            let below =
                vertical(style.layout.padding.bottom) + vertical(style.layout.border.bottom);
            let rise = self.rise(Some(part.element));
            part.y = line.baseline - rise - metrics.ascent - above;
            part.height = above + metrics.ascent + metrics.descent + below;
        }
        line
    }

    /// Ends a line that is too wide, or that others follow which do not show, with an ellipsis.
    fn cut(&mut self, line: &mut Line, width: f32, always: bool) {
        let content = self.content;
        let ellipsis = self.text.width(&self.style.text, ELLIPSIS);
        let limit = (width - ellipsis).max(0.0);
        let end = line
            .fragments
            .last()
            .map_or(0.0, |fragment| fragment.x + fragment.width);
        if !always && end <= width {
            return;
        }
        let too_far = line
            .fragments
            .iter()
            .position(|fragment| fragment.x + fragment.width > limit)
            .unwrap_or(line.fragments.len());
        let mut x = end;
        let mut piece = line.fragments.last().map_or(0, |fragment| fragment.piece);
        if let Some(fragment) = line.fragments.get_mut(too_far) {
            x = fragment.x;
            piece = fragment.piece;
            let mut kept = too_far;
            if let FragmentKind::Text(range) = &mut fragment.kind {
                let style = &content.pieces[fragment.piece].style.text;
                let text = &content.text[range.clone()];
                let fitting = self.text.fit(style, text, limit - fragment.x);
                if fitting > 0 {
                    range.end = range.start + fitting;
                    fragment.width = self.text.width(style, &content.text[range.clone()]);
                    x += fragment.width;
                    kept += 1;
                }
            }
            line.fragments.truncate(kept);
        }
        line.fragments.push(Fragment {
            kind: FragmentKind::Ellipsis,
            piece,
            x,
            width: ellipsis,
            y: line.baseline,
        });
    }
}

/// Collects what flows in one block, in the order of the document.
#[derive(Debug, Default)]
pub(crate) struct InlineBuilder {
    content: InlineContent,
    open: Vec<usize>,
    /// Whether white space would follow other white space or the start of a line.
    swallows_space: bool,
    is_word_started: bool,
}

impl InlineBuilder {
    pub(crate) fn new() -> Self {
        Self {
            swallows_space: true,
            ..Self::default()
        }
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.content.is_blank()
    }

    fn element(&self) -> Option<usize> {
        self.open.last().copied()
    }

    fn push(&mut self, node: NodeId, style: &Rc<BoxStyle>, start: usize) {
        let end = self.content.text.len();
        if start < end {
            self.content.pieces.push(Piece {
                range: start..end,
                style: style.clone(),
                node,
                element: self.element(),
            });
        }
    }

    pub(crate) fn text(&mut self, node: NodeId, style: &Rc<BoxStyle>, text: &str) {
        let white_space = style.text.white_space;
        let start = self.content.text.len();
        for character in text.chars() {
            let is_space = matches!(character, ' ' | '\t' | '\n' | '\r' | '\u{c}');
            if !is_space {
                self.swallows_space = false;
                self.push_character(character, style.text.transform);
                self.is_word_started = character.is_alphanumeric() || character == '\'';
                continue;
            }
            self.is_word_started = false;
            let out = &mut self.content.text;
            match character {
                '\r' => {}
                '\n' if white_space.keeps_breaks => {
                    if white_space.collapses && out.len() > start && out.ends_with(' ') {
                        out.pop();
                    }
                    out.push('\n');
                    self.swallows_space = true;
                }
                '\t' if !white_space.collapses => out.push_str(TAB),
                _ if !white_space.collapses => {
                    out.push(' ');
                    self.swallows_space = false;
                }
                _ if self.swallows_space => {}
                _ => {
                    out.push(' ');
                    self.swallows_space = true;
                }
            }
        }
        self.push(node, style, start);
    }

    fn push_character(&mut self, character: char, transform: TextTransform) {
        let text = &mut self.content.text;
        // The character for boxes would be taken for one of them.
        let character = if character == ATOM {
            '\u{fffd}'
        } else {
            character
        };
        match transform {
            TextTransform::None => text.push(character),
            TextTransform::Uppercase => text.extend(character.to_uppercase()),
            TextTransform::Lowercase => text.extend(character.to_lowercase()),
            TextTransform::Capitalize if !self.is_word_started => {
                text.extend(character.to_uppercase());
            }
            TextTransform::Capitalize => text.push(character),
        }
    }

    pub(crate) fn line_break(&mut self, node: NodeId, style: &Rc<BoxStyle>) {
        let start = self.content.text.len();
        self.content.text.push('\n');
        self.push(node, style, start);
        self.swallows_space = true;
    }

    pub(crate) fn break_opportunity(&mut self) {
        self.content.break_offsets.push(self.content.text.len());
    }

    pub(crate) fn atom(&mut self, node: NodeId, style: &Rc<BoxStyle>, id: BoxId) {
        let offset = self.content.text.len();
        self.content.text.push(ATOM);
        self.content.atoms.push(Atom {
            offset,
            id,
            element: self.element(),
        });
        self.push(node, style, offset);
        self.swallows_space = false;
        self.is_word_started = false;
    }

    pub(crate) fn out_of_flow(&mut self, id: BoxId) {
        self.content.floating.push((self.content.text.len(), id));
    }

    pub(crate) fn open(&mut self, node: NodeId, style: &Rc<BoxStyle>) {
        let element = self.content.elements.len();
        self.content.elements.push(InlineElement {
            node,
            style: style.clone(),
            parent: self.element(),
        });
        self.content.edges.push(Edge {
            offset: self.content.text.len(),
            element,
            is_start: true,
        });
        self.open.push(element);
    }

    pub(crate) fn close(&mut self) {
        if let Some(element) = self.open.pop() {
            self.content.edges.push(Edge {
                offset: self.content.text.len(),
                element,
                is_start: false,
            });
        }
    }

    /// Ends the text at a block. The elements that are open go on after it.
    pub(crate) fn split(&mut self) -> InlineContent {
        let open: Vec<_> = self
            .open
            .iter()
            .map(|element| self.content.elements[*element].clone())
            .collect();
        while !self.open.is_empty() {
            self.close();
        }
        let mut finished = std::mem::replace(self, Self::new()).content;
        finished.trim_end();
        for element in open {
            self.open(element.node, &element.style);
        }
        finished
    }

    pub(crate) fn finish(mut self) -> InlineContent {
        self.content.trim_end();
        self.content
    }
}

impl InlineContent {
    /// Takes the white space at the end away, which never shows.
    fn trim_end(&mut self) {
        let Some(last) = self.pieces.last_mut() else {
            return;
        };
        if !last.style.text.white_space.collapses || !self.text.ends_with(' ') {
            return;
        }
        self.text.pop();
        let end = self.text.len();
        last.range.end = end;
        if last.range.is_empty() {
            self.pieces.pop();
        }
        let edges = self.edges.iter_mut().map(|edge| &mut edge.offset);
        let floating = self.floating.iter_mut().map(|(offset, _)| offset);
        for offset in edges.chain(floating) {
            *offset = (*offset).min(end);
        }
    }
}
