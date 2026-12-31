//! What a screen reader gets of the text: the words that can be seen, and where the caret is.

mod passages;

pub(crate) use passages::Passage;

use crate::{
    change::Bias,
    decoration::Replacement,
    display::{Display, LineSpan, Replaced},
    folding::FOLDS,
    selection::{Selection, Selections},
    view::Editor,
    viewport::VisibleLine,
};
use gpui::{
    A11ySubtreeBuilder, App, Context, Div, EntityId, Pixels, Point, SharedString, Stateful,
    StatefulInteractiveElement, Window,
    accesskit::{
        Action, ActionData, Node, NodeId, Rect, Role, TextDirection, TextPosition, TextSelection,
    },
};
use passages::Parts;
use rustc_hash::FxHashMap;
use std::{
    borrow::Cow,
    cell::RefCell,
    hash::{DefaultHasher, Hash, Hasher},
    mem,
    ops::Range,
    rc::Rc,
};
use unicode_segmentation::UnicodeSegmentation;

/// AccessKit counts the characters of a run and the bytes of a character with one byte.
const LONGEST_RUN: usize = 255;
/// How much text goes to the screen reader before and after the caret. All of it goes with every
/// frame, so more makes typing slower. After the caret is where a reader goes on by itself.
const BEHIND: usize = 2 * 1024;
const AHEAD: usize = 8 * 1024;
/// The same text goes again until the caret is this close to where it starts or ends. A reader may
/// take text that comes and goes for something that was typed or deleted.
const CLOSE_TO_START: usize = 512;
const CLOSE_TO_END: usize = 2 * 1024;
/// How much goes while the reader reads on by itself and nobody types.
const LONGEST_READING: usize = 128 * 1024;
/// How many rows to look up decorations for in one go. One row at a time is slow, and tables take
/// more than their share when there are many.
const ROWS_AT_ONCE: usize = 64;

/// What the last frame gave to the screen reader. Shared with the elements that tell it.
pub(crate) type Told = Rc<RefCell<AccessibleText>>;

pub(crate) struct AccessibleText {
    runs: Vec<Run>,
    ids: Vec<NodeId>,
    /// Which run each node shows.
    nodes: FxHashMap<NodeId, usize>,
    selection: Selection,
    stretch: Option<Stretch>,
}

/// The part of the text that goes to the reader.
#[derive(Clone, Copy)]
struct Stretch {
    start: usize,
    /// How much text comes after it. This stays the same while something is typed inside.
    after: usize,
    text_len: usize,
    /// How much of the text inside is not told, because widgets are there that say something else.
    untold: usize,
}

/// What the text that is told depends on, other than the text.
struct Look<'a> {
    editor: EntityId,
    is_reading: bool,
    selections: &'a Selections,
    visible: &'a [VisibleLine],
    origin: Point<Pixels>,
    scale: f32,
}

impl Default for AccessibleText {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            ids: Vec::new(),
            nodes: FxHashMap::default(),
            selection: Selection::caret(0),
            stretch: None,
        }
    }
}

/// Characters of one row on the screen. What only the node needs moves there.
struct Run {
    /// The row in the text, and which of its runs this is.
    key: (usize, usize),
    text: String,
    lengths: Vec<u8>,
    /// Where each character is in the text of the editor.
    offsets: Vec<usize>,
    /// The part of that text which it stands for, with what is hidden there.
    range: Range<usize>,
    words: Vec<u8>,
    /// Whether the next run goes on in the same row on the screen.
    goes_on: bool,
    /// Whether the last character is a line break.
    ends_line: bool,
    place: Option<Place>,
}

/// Where a run is in the window, in the pixels of the screen.
struct Place {
    area: Rect,
    /// Of each character, when they stand side by side from left to right.
    characters: Option<(Vec<f32>, Vec<f32>)>,
}

/// A character that is read, and where it is in the text of the editor.
struct Character<'a> {
    text: &'a str,
    range: Range<usize>,
    starts_word: bool,
}

impl Stretch {
    fn new(display: &Display, center: usize, last: Option<Self>) -> Self {
        let text = &display.text;
        let len = text.len();
        let keeps = |last: &Self| {
            let Some(end) = len.checked_sub(last.after) else {
                return false;
            };
            let longest = if last.text_len == len {
                LONGEST_READING
            } else {
                BEHIND + AHEAD + CLOSE_TO_END
            };
            last.start >= display.start
                && (last.start == display.start || last.start + CLOSE_TO_START <= center)
                && (last.after == 0 || center + CLOSE_TO_END <= end)
                && last.start <= end
                && (end - last.start).saturating_sub(last.untold) <= longest
        };
        let last = last.filter(keeps).map(|last| Self {
            text_len: len,
            ..last
        });
        last.unwrap_or_else(|| Self {
            start: center.saturating_sub(BEHIND).max(display.start),
            after: len.saturating_sub(center + AHEAD),
            text_len: len,
            untold: 0,
        })
    }
}

impl AccessibleText {
    fn update(&mut self, display: &Display, look: &Look, cx: &mut App) -> Vec<Passage> {
        let text = &display.text;
        let selection = look.selections.primary();
        let center = match look.visible.first() {
            Some(line) if look.is_reading => line.span.range.start,
            _ => selection.head,
        };
        let mut stretch = Stretch::new(display, center, self.stretch);
        let is_new = self.stretch.map(|last| (last.start, last.after))
            != Some((stretch.start, stretch.after));
        let mut end = text.len() - stretch.after;
        let row_of = |offset| text.row_at(text.clip_offset(offset, Bias::Left));
        let mut last_row = row_of(end);
        stretch.untold = 0;
        let start = text.row_at(text.clip_offset(stretch.start, Bias::Left));
        let mut row = start.max(display.first_row());
        let mut runs = Vec::new();
        let mut passages = Vec::new();
        let carets = (!look.is_reading).then_some(look.selections);
        while row <= last_row {
            let first = display.line_at(row);
            let last = display.line_at((first.rows.end + ROWS_AT_ONCE).min(last_row + 1) - 1);
            if runs.is_empty() {
                stretch.start = first.range.start;
            }
            row = last.rows.end.max(first.rows.end);
            let part = first.range.start..last.range.end.max(first.range.end);
            stretch.after = text.len() - part.end;
            let parts = Parts::new(display, part.clone());
            let source = Source {
                text: text.slice(part.clone()),
                start: part.start,
            };
            for (span, replaced) in lines(display, first.rows.start..row, &part) {
                let replaced = tell_widgets(replaced, cx);
                for told in replaced.iter().filter(|told| told.words.is_some()) {
                    let Range { start, end: last } = told.replaced.range;
                    stretch.untold += last - start;
                    if is_new && last > center {
                        end = (end + last - start.max(center)).min(text.len());
                        last_row = row_of(end);
                    }
                }
                let mut visible = look.visible.iter().enumerate();
                let shown = visible.find(|(_, line)| line.span == span);
                let has_next = span.rows.end < text.line_count();
                let next = has_next.then(|| text.line_start(span.rows.end));
                let line_parts = parts.line(display, &span, shown.is_some(), carets);
                let line = runs.len();
                let layout = shown.map(|(_, line)| line);
                let breaks = &line_parts.breaks;
                add_line(&mut runs, &source, &span, &replaced, layout, breaks, next);
                if let Some(shown) = layout {
                    for run in &mut runs[line..] {
                        run.place = Some(run.place_in(shown, look.origin, look.scale));
                    }
                }
                let with_widgets = shown.filter(|(_, line)| !line.layout.widgets.is_empty());
                let lines_with_widgets = with_widgets.map(|(index, _)| index + 1);
                Passage::add_line(
                    &mut passages,
                    display,
                    &line_parts,
                    &runs,
                    line..runs.len(),
                    lines_with_widgets,
                );
            }
        }
        let id = |run: &Run| {
            let mut hasher = DefaultHasher::default();
            ("text run", look.editor, run.key).hash(&mut hasher);
            NodeId(hasher.finish())
        };
        self.ids = runs.iter().map(id).collect();
        let nodes = self.ids.iter().enumerate();
        self.nodes = nodes.map(|(index, id)| (*id, index)).collect();
        self.runs = runs;
        self.selection = selection;
        self.stretch = Some(stretch);
        passages
    }

    /// Makes room for a reader that reads on by itself and is at `offset`.
    fn read_on(&mut self, offset: usize) {
        if let Some(stretch) = &mut self.stretch {
            let longest = LONGEST_READING + stretch.untold;
            let end = (offset + AHEAD).min(stretch.start + longest);
            stretch.after = stretch.after.min(stretch.text_len.saturating_sub(end));
        }
    }

    /// Each run can be told once.
    fn tell(&mut self, runs: Range<usize>, builder: &mut A11ySubtreeBuilder) {
        for index in runs {
            let run = &mut self.runs[index];
            let mut node = run.take_node();
            if run.goes_on
                && let Some(next) = self.ids.get(index + 1)
            {
                node.set_next_on_line(*next);
            }
            if let Some(previous) = index.checked_sub(1)
                && self.runs[previous].goes_on
            {
                node.set_previous_on_line(self.ids[previous]);
            }
            node.add_action(Action::ScrollIntoView);
            builder.push_child(self.ids[index], node);
        }
    }

    fn tell_selection(&self, builder: &mut A11ySubtreeBuilder) {
        let Selection {
            anchor,
            head,
            affinity,
            ..
        } = self.selection;
        let position = |offset, affinity| {
            let (run, character_index) = self.position(offset, affinity)?;
            Some(TextPosition {
                node: self.ids[run],
                character_index,
            })
        };
        let head = position(head, affinity);
        let anchor = position(anchor, affinity).or(head);
        if let (Some(anchor), Some(focus)) = (anchor, head) {
            builder
                .parent_node()
                .set_text_selection(TextSelection { anchor, focus });
        }
    }

    fn text(&self, runs: Range<usize>) -> String {
        let text: String = self.runs[runs].iter().map(|run| &*run.text).collect();
        text.trim().to_owned()
    }

    /// Around the runs that are on the screen.
    fn area(&self, runs: Range<usize>) -> Option<Rect> {
        let places = self.runs[runs].iter().filter_map(|run| run.place.as_ref());
        places.map(|place| place.area).reduce(|a, b| a.union(b))
    }

    /// The run and the character that a caret stands before. Nothing for a caret far from the text
    /// that was given.
    fn position(&self, offset: usize, affinity: Bias) -> Option<(usize, usize)> {
        let index = self
            .runs
            .partition_point(|run| run.range.start <= offset)
            .checked_sub(1)?;
        let run = &self.runs[index];
        if offset == run.range.start
            && affinity == Bias::Left
            && let Some(previous) = index.checked_sub(1)
            && self.runs[previous].range.end == offset
            && !self.runs[previous].ends_line
        {
            return Some((previous, self.runs[previous].offsets.len()));
        }
        if offset > run.range.end {
            return None;
        }
        let character = run.offsets.partition_point(|start| *start < offset);
        let ends_line = run.ends_line && character == run.offsets.len();
        Some((index, character - usize::from(ends_line)))
    }

    fn offset(&self, position: &TextPosition) -> Option<usize> {
        let run = &self.runs[*self.nodes.get(&position.node)?];
        let offset = run.offsets.get(position.character_index);
        Some(offset.copied().unwrap_or(run.range.end))
    }
}

impl Run {
    /// Where the first character that is read is in the text.
    fn first(&self) -> usize {
        self.offsets.first().copied().unwrap_or(self.range.start)
    }

    fn take_node(&mut self) -> Node {
        let mut node = Node::new(Role::TextRun);
        node.set_value(mem::take(&mut self.text));
        node.set_character_lengths(mem::take(&mut self.lengths));
        node.set_word_starts(mem::take(&mut self.words));
        if let Some(place) = self.place.take() {
            node.set_bounds(place.area);
            if let Some((positions, widths)) = place.characters {
                node.set_text_direction(TextDirection::LeftToRight);
                node.set_character_positions(positions);
                node.set_character_widths(widths);
            }
        }
        node
    }

    fn place_in(&self, line: &VisibleLine, origin: Point<Pixels>, scale: f32) -> Place {
        let start = line.span.range.start;
        let end = line.span.range.end;
        let caret = |offset: usize, side| line.layout.caret(offset.min(end) - start, side);
        let starts = self
            .offsets
            .iter()
            .map(|offset| caret(*offset, Bias::Right));
        let mut carets: Vec<_> = starts.collect();
        let mut last = caret(self.range.end, Bias::Left);
        // The next cell of a table is not where this one ends.
        if let Some(before) = carets.last().filter(|before| before.row != last.row) {
            last = *before;
        }
        carets.push(last);
        let pixels = |length: Pixels| f32::from(length) * scale;
        // The words of a widget are all at its start.
        let is_of_widget = self.offsets.len() > 1 && self.offsets.first() == self.offsets.last();
        let mut pairs = carets.windows(2);
        let is_side_by_side =
            !is_of_widget && pairs.all(|pair| pair[0].row == pair[1].row && pair[0].x <= pair[1].x);
        let (left, right, top, bottom) = if is_side_by_side {
            let (first, last) = (carets[0], carets[carets.len() - 1]);
            (first.x, last.x, first.top, first.top + first.height)
        } else {
            let area = line.layout.text_box;
            (area.left(), area.right(), area.top(), area.bottom())
        };
        let (x, y) = (origin.x, origin.y + line.y);
        let characters = is_side_by_side.then(|| {
            let positions = carets[..self.offsets.len()]
                .iter()
                .map(|caret| pixels(caret.x - left));
            let widths = carets.windows(2).map(|pair| pixels(pair[1].x - pair[0].x));
            (positions.collect(), widths.collect())
        });
        Place {
            area: Rect {
                x0: pixels(x + left).into(),
                y0: pixels(y + top).into(),
                x1: pixels(x + right).into(),
                y1: pixels(y + bottom).into(),
            },
            characters,
        }
    }
}

/// Something that is replaced, and what to read for it when that is not up to the kind.
struct Spoken<'a> {
    replaced: Replaced<'a>,
    words: Option<String>,
}

fn tell_widgets<'a>(replaced: Vec<Replaced<'a>>, cx: &mut App) -> Vec<Spoken<'a>> {
    let told = replaced.into_iter().map(|replaced| {
        let words = match replaced.replacement {
            Replacement::Inline(widget) | Replacement::Block(widget) => widget.words(cx),
            _ => None,
        };
        Spoken { replaced, words }
    });
    told.collect()
}

/// The text of some lines, read in one go.
struct Source<'a> {
    text: Cow<'a, str>,
    start: usize,
}

impl Source<'_> {
    fn slice(&self, range: Range<usize>) -> &str {
        &self.text[range.start - self.start..range.end - self.start]
    }
}

/// The lines of `rows`, each with what is replaced in it. Same as asking for one line after the
/// other, but the decorations are looked up once.
fn lines<'a>(
    display: &'a Display,
    rows: Range<usize>,
    range: &Range<usize>,
) -> Vec<(LineSpan, Vec<Replaced<'a>>)> {
    let text = &display.text;
    let mut replaced = display.replacements(range.clone()).into_iter().peekable();
    let mut lines = Vec::with_capacity(rows.len());
    let mut row = rows.start;
    while row < rows.end {
        let start = text.line_start(row);
        let mut end = text.line_range(row).end;
        let mut here = Vec::new();
        row += 1;
        while let Some(found) = replaced.next_if(|found| found.range.start <= end) {
            while row < rows.end && found.range.end >= text.line_start(row) {
                end = text.line_range(row).end;
                row += 1;
            }
            here.push(found);
        }
        let rows = lines
            .last()
            .map_or(rows.start, |(last, _): &(LineSpan, _)| last.rows.end)..row;
        let range = start..end;
        lines.push((LineSpan { rows, range }, here));
    }
    lines
}

fn add_line(
    runs: &mut Vec<Run>,
    source: &Source,
    span: &LineSpan,
    replaced: &[Spoken],
    shown: Option<&VisibleLine>,
    breaks: &[usize],
    next: Option<usize>,
) {
    let (text, sources) = read(source, &span.range, replaced);
    let row_starts = shown.map_or_else(Vec::new, |line| line.layout.wrapped_row_starts());
    let mut row_starts = row_starts.into_iter().peekable();
    let mut characters = characters(&text, &sources, span.range.end);
    if let Some(next) = next {
        characters.push(Character {
            text: "\n",
            range: span.range.end..next,
            starts_word: false,
        });
    }
    let mut breaks = breaks.iter().peekable();
    let first = runs.len();
    let mut run = Run::new((span.rows.start, 0), span.range.start);
    for (index, character) in characters.iter().enumerate() {
        let mut starts_row = false;
        while row_starts
            .next_if(|start| span.range.start + start <= character.range.start)
            .is_some()
        {
            starts_row = true;
        }
        let mut starts_part = false;
        while breaks
            .next_if(|start| **start <= character.range.start)
            .is_some()
        {
            starts_part = true;
        }
        let is_full = run.lengths.len() == LONGEST_RUN
            || (character.starts_word && {
                let rest = characters[index..].iter().take(LONGEST_RUN);
                let word = 1 + rest.skip(1).take_while(|next| !next.starts_word).count();
                word < LONGEST_RUN && run.lengths.len() + word > LONGEST_RUN
            });
        if !run.lengths.is_empty() && (starts_row || starts_part || is_full) {
            let next = Run::new(
                (span.rows.start, runs.len() + 1 - first),
                character.range.start,
            );
            run.goes_on = !starts_row;
            run.range.end = character.range.start;
            runs.push(mem::replace(&mut run, next));
        }
        run.add(character);
    }
    run.ends_line = next.is_some();
    run.range.end = characters
        .last()
        .map_or(span.range.end, |last| last.range.end);
    runs.push(run);
}

impl Run {
    fn new(key: (usize, usize), start: usize) -> Self {
        Self {
            key,
            text: String::new(),
            lengths: Vec::new(),
            offsets: Vec::new(),
            range: start..start,
            words: Vec::new(),
            goes_on: false,
            ends_line: false,
            place: None,
        }
    }

    fn add(&mut self, character: &Character) {
        if character.starts_word {
            self.words
                .push(u8::try_from(self.lengths.len()).unwrap_or(u8::MAX));
        }
        self.text.push_str(character.text);
        self.lengths
            .push(u8::try_from(character.text.len()).unwrap_or(u8::MAX));
        self.offsets.push(character.range.start);
    }
}

/// The text of a line as it is read, and where its parts come from: the start of a part in it, and
/// what it stands for in the text of the editor.
fn read(
    source: &Source,
    line: &Range<usize>,
    replaced: &[Spoken],
) -> (String, Vec<(usize, Range<usize>)>) {
    let mut text = String::new();
    let mut sources = Vec::new();
    let mut offset = line.start;
    let mut add = |part: &str, range: Range<usize>| {
        if !part.is_empty() {
            sources.push((text.len(), range));
            text.push_str(part);
        }
    };
    for Spoken { replaced, words } in replaced {
        let Replaced {
            range,
            replacement,
            layer,
        } = replaced;
        let spoken = match replacement {
            _ if *layer == FOLDS => "…",
            Replacement::Inline(_) | Replacement::Block(_) if let Some(words) = words => words,
            Replacement::Gap if line.start < range.start && range.end < line.end => "\t",
            Replacement::Indent => " ",
            Replacement::Hidden | Replacement::Gap => "",
            _ => continue,
        };
        if range.end <= offset || range.start >= line.end {
            continue;
        }
        let start = range.start.max(offset);
        add(source.slice(offset..start), offset..start);
        offset = range.end.min(line.end);
        add(spoken, start..offset);
    }
    add(source.slice(offset..line.end), offset..line.end);
    (text, sources)
}

fn characters<'a>(
    text: &'a str,
    sources: &[(usize, Range<usize>)],
    end: usize,
) -> Vec<Character<'a>> {
    let mut words = text
        .split_word_bound_indices()
        .filter(|(_, word)| word.chars().any(char::is_alphanumeric))
        .map(|(start, _)| start)
        .peekable();
    let mut sources = sources.iter().peekable();
    let mut source = (0, end..end);
    let mut characters = Vec::with_capacity(text.len());
    for (start, character) in text.grapheme_indices(true) {
        while let Some(next) = sources.next_if(|(from, _)| *from <= start) {
            source = next.clone();
        }
        let (from, range) = &source;
        let next = sources.peek().map_or(text.len(), |(next, _)| *next);
        let is_itself = next - from == range.len();
        let offset = if is_itself {
            range.start + start - from
        } else {
            range.start
        };
        let length = if is_itself {
            character.len()
        } else {
            range.len()
        };
        let starts_word = words.next_if(|word| *word <= start).is_some();
        // A character may be longer than AccessKit can say, such as many accents on one letter.
        let mut rest = character;
        let mut offset = offset;
        while rest.len() > LONGEST_RUN {
            let cut = rest.floor_char_boundary(LONGEST_RUN);
            let (part, after) = rest.split_at(cut);
            characters.push(Character {
                text: part,
                range: offset..offset + cut,
                starts_word: false,
            });
            (rest, offset) = (after, offset + cut);
        }
        characters.push(Character {
            text: rest,
            range: offset..offset + length,
            starts_word,
        });
    }
    characters
}

impl Editor {
    /// What the text is called for people who do not see it, such as the name of the note.
    pub fn set_name(&mut self, name: impl Into<SharedString>, cx: &mut Context<Self>) {
        let name = name.into();
        if self.name.as_ref() != Some(&name) {
            self.name = Some(name);
            cx.notify();
        }
    }

    /// Tells the screen reader what the element with the focus is. A field with one line says that
    /// itself.
    pub(crate) fn readable(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        if self.is_single_line() {
            return root;
        }
        let told = self.told.clone();
        let role = if self.is_reading {
            Role::Document
        } else {
            Role::MultilineTextInput
        };
        let root = match &self.name {
            Some(name) => root.aria_label(name.clone()),
            None => root,
        };
        let select = cx.listener(|editor, data: &Option<ActionData>, _, cx| {
            editor.select_for_reader(data.as_ref(), cx);
        });
        root.role(role)
            .a11y_synthetic_children(move |builder| told.borrow().tell_selection(builder))
            .on_a11y_action(Action::SetTextSelection, move |data, window, cx| {
                select(&data.cloned(), window, cx);
            })
    }

    /// Reads the frame for the screen reader. Nothing while there is none.
    pub(crate) fn accessible_passages(
        &self,
        visible: &[VisibleLine],
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Passage> {
        if !window.is_a11y_active() || self.is_single_line() {
            return Vec::new();
        }
        let look = Look {
            editor: cx.entity_id(),
            is_reading: self.is_reading,
            selections: &self.selections,
            visible,
            origin,
            scale: window.scale_factor(),
        };
        let passages = self.told.borrow_mut().update(&self.display, &look, cx);
        let told = self.told.borrow();
        for (id, run) in told.ids.iter().zip(&told.runs) {
            let (editor, Range { start: offset, end }) = (cx.weak_entity(), run.range.clone());
            window.on_a11y_action(*id, Action::ScrollIntoView, move |_, _, cx| {
                editor
                    .update(cx, |editor, cx| {
                        editor.told.borrow_mut().read_on(end);
                        editor.scroll_to_offset(offset, cx);
                    })
                    .unwrap_or_else(|error| log::debug!("the editor is gone: {error}"));
            });
        }
        passages
    }

    /// The screen reader moved the caret or selected something.
    pub(crate) fn select_for_reader(&mut self, data: Option<&ActionData>, cx: &mut Context<Self>) {
        let Some(ActionData::SetTextSelection(TextSelection { anchor, focus })) = data else {
            return;
        };
        let told = self.told.borrow();
        let ends = told.offset(anchor).zip(told.offset(focus));
        drop(told);
        if let Some((anchor, head)) = ends {
            self.set_selections(Selection::new(anchor, head), cx);
        }
    }
}
