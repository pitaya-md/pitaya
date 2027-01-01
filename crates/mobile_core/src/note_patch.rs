use std::{collections::BTreeMap, iter, ops::Range};

use markdown::Document;
use note_text::{
    Context, Element, Part, Reveal,
    code::{Code, Colored, Uncolored},
    visit_parts,
};
use text::Snapshot;
use theme::CalloutTypes;

use crate::note_look::{LineKey, LineLayer, NoteLook, TextKey, TextLayer};

/// How a part of a note looks. It always has whole lines. Offsets and lengths are in UTF-16 units,
/// as both systems count them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotePatch {
    pub start: u32,
    pub length: u32,
    /// They follow each other from `start`, without gaps.
    pub spans: Vec<NoteSpan>,
    /// Lines that are not here have the line style 0.
    pub lines: Vec<NoteLines>,
}

/// A stretch of the source with one look.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteSpan {
    pub length: u32,
    /// For [`NoteLook::text_styles`].
    pub style: u32,
    pub content: SpanContent,
}

/// What shows where a stretch of the source is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum SpanContent {
    Text,
    /// Syntax that takes no room, because the cursor is not in what it belongs to.
    Hidden,
    /// Takes the room from the first indent of its line to the other one.
    Bullet,
    /// Takes the same room as a bullet.
    Checkbox {
        is_checked: bool,
    },
    /// Drawn across the line.
    Rule,
    /// The icon of a callout, and its name when it has no title.
    CalloutTitle {
        /// For [`NoteLook::callout_titles`].
        number: u32,
    },
}

/// Whole lines that follow each other and have one look.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct NoteLines {
    pub start: u32,
    pub length: u32,
    /// For [`NoteLook::line_styles`].
    pub style: u32,
}

impl NotePatch {
    /// What looks different from `before`, which had the same part before an edit that `edited`
    /// covers now. `None` when they are not the same part.
    pub(crate) fn changed_since(&self, before: &Self, edited: Range<u32>) -> Option<Range<u32>> {
        let end = self.start + self.length;
        if before.start != self.start || edited.start < self.start || end < edited.end {
            return None;
        }
        let is_same = |(new, old): &(&NoteSpan, &NoteSpan)| new == old;
        let length = |(span, _): (&NoteSpan, &NoteSpan)| span.length;
        let pairs = self.spans.iter().zip(&before.spans);
        let first: u32 = pairs.take_while(is_same).map(length).sum();
        let pairs = self.spans.iter().rev().zip(before.spans.iter().rev());
        let last: u32 = pairs.take_while(is_same).map(length).sum();

        let mut changed = edited.start.min(self.start + first)..edited.end.max(end - last);
        let grown = i64::from(self.length) - i64::from(before.length);
        for (range, moved) in [(self.start..edited.start, 0), (edited.end..end, grown)] {
            let mut at = range.start;
            while at < range.end {
                let (style, until) = self.line_style(at);
                let (old_style, old_until) =
                    before.line_style(u32::try_from(i64::from(at) - moved).ok()?);
                let old_until = i64::from(old_until) + moved;
                let next = i64::from(until.min(range.end)).min(old_until) as u32;
                if style != old_style {
                    changed = changed.start.min(at)..changed.end.max(next);
                }
                at = next.max(at + 1);
            }
        }
        Some(changed)
    }

    /// The style of the line at `offset`, and where another one can start.
    fn line_style(&self, offset: u32) -> (u32, u32) {
        let next = (self.lines).partition_point(|line| line.start + line.length <= offset);
        match self.lines.get(next) {
            Some(line) if line.start <= offset => (line.style, line.start + line.length),
            Some(line) => (0, line.start),
            None => (0, u32::MAX),
        }
    }

    /// Only what is in `range`, which has whole lines of it.
    pub(crate) fn cut(self, range: Range<u32>) -> Self {
        let clip = |start: u32, length: u32| {
            let end = (start + length).min(range.end);
            let start = start.max(range.start);
            (start < end).then(|| (start, end - start))
        };
        let mut at = self.start;
        let spans = self.spans.into_iter().filter_map(|span| {
            let start = at;
            at += span.length;
            let (_, length) = clip(start, span.length)?;
            Some(NoteSpan { length, ..span })
        });
        let lines = self.lines.into_iter().filter_map(|line| {
            let (start, length) = clip(line.start, line.length)?;
            Some(NoteLines {
                start,
                length,
                ..line
            })
        });
        Self {
            spans: spans.collect(),
            lines: lines.collect(),
            start: range.start,
            length: range.end - range.start,
        }
    }
}

pub(crate) struct Painter<'a> {
    pub source: &'a str,
    pub text: Snapshot,
    pub document: &'a Document,
    pub look: &'a NoteLook,
    /// Where the callouts start that are not folded as their source says.
    pub toggled: &'a [usize],
    /// Where the cursor or the selection is. Syntax shows only there.
    pub cursor: Option<Range<usize>>,
}

/// Something in place of a part of the source.
struct Cover {
    range: Range<usize>,
    content: SpanContent,
    reveal: Option<Reveal>,
}

#[derive(Default)]
struct Parts {
    marks: Vec<(Range<usize>, TextLayer)>,
    lines: BTreeMap<usize, Vec<LineLayer>>,
    covers: Vec<Cover>,
    code: Vec<Code>,
    /// Where the element that stands for the marker of an item ends, and what reveals it.
    marker: Option<(usize, Range<usize>)>,
    /// The name of the language of each block that has a button to copy it, by its first line.
    languages: BTreeMap<usize, Box<str>>,
    /// Lines that are left out, until a selection is all in the second range.
    gaps: Vec<(Range<usize>, Range<usize>)>,
    /// Where the callouts start that can be folded.
    foldable: Vec<usize>,
    /// Whether the last callout has a title.
    has_title: bool,
}

/// What a tap does before it can move the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Button {
    /// The marker of the task, and whether it is done.
    Checkbox(Range<usize>, bool),
    /// Where the callout starts.
    Fold(usize),
}

impl Parts {
    fn add(&mut self, part: Part, look: &NoteLook) {
        match part {
            Part::Mark {
                range,
                mark,
                heading_level,
            } => self.marks.push((
                range,
                TextLayer::Mark {
                    mark,
                    heading_level,
                },
            )),
            Part::CalloutTitle { range, kind } => {
                let title = TextLayer::CalloutTitle(look.callout(kind));
                self.marks.push((range, title));
            }
            Part::Line { start, look: line } => {
                let layers = self.lines.entry(start).or_default();
                layers.push(look.line_layer(&line));
            }
            Part::Hidden { range, reveal } => self.covers.push(Cover {
                range,
                content: SpanContent::Hidden,
                reveal,
            }),
            Part::Indent(range) => {
                if let Some((end, scope)) = self.marker.take()
                    && end == range.start
                {
                    self.covers.push(Cover {
                        range,
                        content: SpanContent::Hidden,
                        reveal: Some(Reveal::By(scope)),
                    });
                }
            }
            Part::Replaced {
                range,
                element,
                revealed_by,
            } => {
                let content = match element {
                    Element::Rule => SpanContent::Rule,
                    Element::Bullet => SpanContent::Bullet,
                    Element::Checkbox { is_checked } => SpanContent::Checkbox { is_checked },
                    Element::CalloutIcon { kind, has_title } => {
                        self.has_title = has_title;
                        SpanContent::CalloutTitle {
                            number: look.callout_title_number(kind, has_title, None),
                        }
                    }
                    _ => return,
                };
                if matches!(content, SpanContent::Bullet | SpanContent::Checkbox { .. }) {
                    self.marker = Some((range.end, revealed_by.clone()));
                }
                self.covers.push(Cover {
                    range,
                    content,
                    reveal: Some(Reveal::By(revealed_by)),
                });
            }
            // The source stays until the views can draw what stands for it.
            Part::Inserted {
                offset,
                element: Element::Inline { .. },
                ..
            } => {
                self.covers
                    .pop_if(|cover| cover.range.end == offset && cover.reveal.is_some());
            }
            Part::Inserted {
                element:
                    Element::FoldButton {
                        kind, is_collapsed, ..
                    },
                ..
            } => {
                let number = look.callout_title_number(kind, self.has_title, Some(is_collapsed));
                let mut covers = self.covers.iter_mut().rev();
                let title =
                    covers.find(|cover| matches!(cover.content, SpanContent::CalloutTitle { .. }));
                if let Some(title) = title {
                    title.content = SpanContent::CalloutTitle { number };
                }
            }
            Part::Inserted {
                offset,
                element: Element::CopyButton { language },
                ..
            } => {
                self.languages.insert(offset, language.into());
            }
            Part::Gap {
                range,
                revealed_inside,
            } => self.gaps.push((range, revealed_inside)),
            Part::Foldable(start) => self.foldable.push(start),
            Part::Code(code) => self.code.push(code),
            Part::Room { .. }
            | Part::Inserted { .. }
            | Part::Table { .. }
            | Part::Cell(_)
            | Part::Link { .. } => {}
        }
    }

    /// Takes away what the cursor reveals. Of nested ranges only the innermost one counts, unless
    /// the cursor touches what an outer one covers.
    fn reveal(&mut self, cursor: &Range<usize>) {
        let touched: Vec<_> = self
            .covers
            .iter()
            .filter_map(|cover| Some((cover.range.clone(), cover.scope()?.clone())))
            .filter(|(_, scope)| touches(scope, cursor))
            .collect();
        self.covers.retain(|cover| {
            let Some(scope) = cover.scope().filter(|scope| touches(scope, cursor)) else {
                return true;
            };
            let is_throughout = matches!(cover.reveal, Some(Reveal::Throughout(_)));
            if is_throughout || touches(&cover.range, cursor) || !contains(scope, cursor) {
                return false;
            }
            let mut is_innermost = true;
            for (other, other_scope) in &touched {
                if other_scope == scope {
                    if touches(other, cursor) {
                        return false;
                    }
                } else if contains(scope, other_scope) && contains(other_scope, cursor) {
                    is_innermost = false;
                }
            }
            !is_innermost
        });
    }
}

impl Cover {
    fn scope(&self) -> Option<&Range<usize>> {
        match self.reveal.as_ref()? {
            Reveal::By(scope) | Reveal::Throughout(scope) => Some(scope),
        }
    }
}

fn touches(one: &Range<usize>, other: &Range<usize>) -> bool {
    one.start <= other.end && other.start <= one.end
}

fn contains(outer: &Range<usize>, inner: &Range<usize>) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

impl Painter<'_> {
    /// Widens `range` to the lines of the pieces that it touches, and the blank lines after them.
    pub fn around(&self, range: Range<usize>) -> Range<usize> {
        let range = self.line_start(range.start)..range.end;
        let touched = self.document.pieces_in(range.clone());
        let Range { start, end } = touched.fold(range, |range, piece| {
            let piece = piece.range();
            range.start.min(piece.start)..range.end.max(piece.end)
        });
        let len = self.source.len();
        let mut next = self.document.pieces_in(end..len);
        let next = next.find_map(|piece| {
            let start = piece.range().start;
            (start > end).then_some(start)
        });
        self.line_start(start)..next.map_or(len, |next| self.line_start(next).max(end))
    }

    fn line_start(&self, offset: usize) -> usize {
        self.text.line_start_before(offset)
    }

    /// What is in `range`, which [`Self::around`] gave.
    fn parts(&self, range: Range<usize>) -> Parts {
        let mut parts = Parts::default();
        let context = Context {
            toggled: self.toggled,
            callout_types: &CalloutTypes::default(),
            is_missing: &|_| false,
        };
        visit_parts(self.source, self.document, range, &context, &mut |part| {
            parts.add(part, self.look)
        });
        if let Some(cursor) = &self.cursor {
            parts.reveal(cursor);
        }
        for (range, inside) in std::mem::take(&mut parts.gaps) {
            let is_revealed =
                (self.cursor.as_ref()).is_some_and(|cursor| contains(&inside, cursor));
            if !is_revealed {
                parts.covers.push(Cover {
                    range,
                    content: SpanContent::Hidden,
                    reveal: None,
                });
            }
        }
        parts.covers.sort_by_key(|cover| cover.range.start);
        parts
    }

    /// What a tap on the character at `offset` does. The cursor goes into syntax that shows, and a
    /// callout folds at its whole title while nobody writes.
    pub fn button_at(&self, offset: usize) -> Option<Button> {
        let parts = self.parts(self.around(offset..offset));
        let on_button = parts.covers.iter().find_map(|cover| {
            if !cover.range.contains(&offset) {
                return None;
            }
            match cover.content {
                SpanContent::Checkbox { is_checked } => {
                    Some(Button::Checkbox(cover.range.clone(), is_checked))
                }
                SpanContent::CalloutTitle { .. } => Some(Button::Fold(cover.range.start)),
                _ => None,
            }
        });
        let on_title = || {
            let line = self.whole_line(self.line_start(offset));
            let mut foldable = parts.foldable.iter().copied();
            let callout = foldable.find(|start| line.contains(start))?;
            self.cursor.is_none().then_some(Button::Fold(callout))
        };
        match on_button.or_else(on_title)? {
            Button::Fold(start) if !parts.foldable.contains(&start) => None,
            button => Some(button),
        }
    }

    /// Where lines start that would be left out without the cursor in them.
    pub fn gap_at_cursor(mut self) -> Option<usize> {
        let cursor = self.cursor.take()?;
        let parts = self.parts(self.around(cursor.clone()));
        let gap = parts.covers.iter().find(|cover| {
            cover.content == SpanContent::Hidden
                && cover.range.start < cursor.end
                && cursor.start <= cover.range.end
                && self.source[cover.range.clone()].contains('\n')
        })?;
        Some(gap.range.start)
    }

    /// Where the code starts that the button in the line of `offset` copies.
    pub fn code_block_at(&self, offset: usize) -> Option<usize> {
        let parts = self.parts(self.around(offset..offset));
        let line = self.whole_line(self.line_start(offset));
        parts.languages.range(line).next().map(|(start, _)| *start)
    }

    /// Paints `range`, which [`Self::around`] gave.
    pub fn paint(&self, range: Range<usize>) -> NotePatch {
        let mut parts = self.parts(range.clone());
        let uncolored = Uncolored {
            ranges: Vec::new(),
            code: std::mem::take(&mut parts.code),
        };
        let tokens = Colored::new(self.text.clone(), uncolored).tokens;
        let tokens = tokens.into_iter();
        (parts.marks).extend(tokens.map(|(range, token)| (range, TextLayer::Token(token))));
        let units = self.text.range_to_utf16(&range);
        NotePatch {
            start: units.start as u32,
            length: units.len() as u32,
            lines: self.lines(&range, &parts),
            spans: self.spans(&range, &parts),
        }
    }

    /// The whole line that starts at `start`, with its break.
    fn whole_line(&self, start: usize) -> Range<usize> {
        let line_break = self.source[start..].find('\n');
        start..line_break.map_or(self.source.len(), |length| start + length + 1)
    }

    fn lines(&self, range: &Range<usize>, parts: &Parts) -> Vec<NoteLines> {
        let mut lines: Vec<NoteLines> = Vec::new();
        let mut covers = parts.covers.iter().peekable();
        let mut active: Vec<&Cover> = Vec::new();
        for (start, layers) in parts.lines.range(range.clone()) {
            let line = self.whole_line(*start);
            active.retain(|cover| cover.range.end > line.start);
            active.extend(iter::from_fn(|| {
                covers.next_if(|cover| cover.range.start < line.end)
            }));
            let text_end = line.start
                + self.source[line.clone()]
                    .trim_end_matches(['\r', '\n'])
                    .len();
            let is_hidden = active.iter().any(|cover| {
                cover.content == SpanContent::Hidden
                    && cover.range.start < line.start
                    && cover.range.end >= text_end
            });
            let mut languages = parts.languages.range(line.clone());
            let style = self.look.line_number(LineKey {
                layers: layers.clone(),
                is_hidden,
                code_language: languages
                    .find_map(|(at, name)| line.contains(at).then(|| name.clone())),
            });
            if style == 0 {
                continue;
            }
            let units = self.text.range_to_utf16(&line);
            let (start, length) = (units.start as u32, units.len() as u32);
            match lines.last_mut() {
                Some(last) if last.style == style && last.start + last.length == start => {
                    last.length += length;
                }
                _ => lines.push(NoteLines {
                    start,
                    length,
                    style,
                }),
            }
        }
        lines
    }

    fn spans(&self, range: &Range<usize>, parts: &Parts) -> Vec<NoteSpan> {
        let mut marks: Vec<_> = parts.marks.iter().enumerate().collect();
        marks.sort_by_key(|(_, (mark, _))| mark.start);
        let edges = parts.marks.iter().map(|(mark, _)| mark);
        let edges = edges.chain(parts.covers.iter().map(|cover| &cover.range));
        let line_edges = parts.lines.keys().map(|start| self.whole_line(*start));
        let edges = edges.cloned().chain(line_edges).chain([range.clone()]);
        let mut cuts: Vec<usize> = edges
            .flat_map(|edge| [edge.start, edge.end])
            .filter(|cut| (range.start..=range.end).contains(cut))
            .collect();
        cuts.sort_unstable();
        cuts.dedup();

        let mut marks = marks.into_iter().peekable();
        let mut covers = parts.covers.iter().peekable();
        let mut active_marks = Vec::new();
        let mut active_covers: Vec<&Cover> = Vec::new();
        let mut line = (range.start..range.start, &[][..]);
        let mut spans: Vec<NoteSpan> = Vec::with_capacity(cuts.len());
        for cut in cuts.windows(2) {
            let (start, end) = (cut[0], cut[1]);
            if let Some(layers) = parts.lines.get(&start) {
                line = (self.whole_line(start), layers);
            } else if start >= line.0.end {
                line.1 = &[];
            }
            active_marks.retain(|(_, (mark, _)): &(usize, &(Range<usize>, _))| mark.end > start);
            while let Some(mark) = marks.next_if(|(_, (mark, _))| mark.start <= start) {
                let place = active_marks.partition_point(|(index, _)| *index < mark.0);
                active_marks.insert(place, mark);
            }
            active_covers.retain(|cover| cover.range.end > start);
            active_covers.extend(iter::from_fn(|| {
                covers.next_if(|cover| cover.range.start <= start)
            }));

            let mut contents = active_covers.iter().map(|cover| cover.content);
            let is_hidden = contents
                .clone()
                .any(|content| content == SpanContent::Hidden);
            let content = match is_hidden {
                true => SpanContent::Hidden,
                false => contents.next().unwrap_or(SpanContent::Text),
            };
            let style = self.look.text_number(TextKey {
                lines: line.1.to_vec(),
                marks: active_marks.iter().map(|(_, (_, layer))| *layer).collect(),
            });
            let units = self.source[start..end].chars().map(char::len_utf16);
            let length = units.sum::<usize>() as u32;
            match spans.last_mut() {
                Some(last) if last.style == style && last.content == content => {
                    last.length += length;
                }
                _ => spans.push(NoteSpan {
                    length,
                    style,
                    content,
                }),
            }
        }
        spans
    }
}
