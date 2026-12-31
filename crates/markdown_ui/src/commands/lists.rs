use super::{
    Answer, CommandError, Note,
    note::{Edits, follow},
    place::{Container, Level, Markers, Place, blanks, children, columns, items, level_at},
};
use editor::{Bias, Selection, Selections};
use markdown::{Block, BlockKind, List, ListKind, Section};
use rustc_hash::FxHashSet;
use std::ops::Range;

/// The columns that nested content can start at after the one where it has to.
const INDENTATION_ROOM: usize = 4;

/// Starts a new line that goes on with the list, task or quote around each caret. On a line that
/// has nothing but the marker it leaves the list or quote instead.
pub fn insert_newline(mut note: Note, selections: &Selections) -> Answer {
    let carets = note.delete_selected(selections)?;
    break_lines(note, &carets, Note::next_line)
}

/// Starts a new line inside the list item or quote around each caret.
pub fn insert_line_break(mut note: Note, selections: &Selections) -> Answer {
    let carets = note.delete_selected(selections)?;
    break_lines(note, &carets, |note, at| {
        let place = note.place(at);
        if place.levels.is_empty() {
            return None;
        }
        let at = note.after_markers(&place, at);
        Some(note.split_line(at, &note.content_prefix(&place.levels)))
    })
}

/// How a caret starts a new line.
#[derive(Default)]
struct LineBreak {
    edits: Edits,
    /// The start of the edit that the caret ends up in, and how far it is from there.
    caret: (usize, usize),
    /// The caret stays, and the item it is in moves out of its parent.
    moves_out: bool,
    /// An item of the list that follows a removed one.
    next_item: Option<usize>,
}

fn break_lines(
    mut note: Note,
    carets: &Selections,
    plan: impl Fn(&Note, usize) -> Option<LineBreak>,
) -> Answer {
    let breaks: Vec<_> = carets
        .iter()
        .map(|caret| (caret, plan(&note, caret.head)))
        .collect();
    if breaks.iter().all(|(_, planned)| planned.is_none()) {
        return Ok(None);
    }
    let primary = carets.primary();
    let mut edits = Edits::new();
    let mut planned_carets = Vec::new();
    let mut anchors = Vec::new();
    for (caret, planned) in breaks {
        let mut planned = planned.unwrap_or_else(|| note.split_line(caret.head, ""));
        let edited = edits.last().map_or(0, |(range, _)| range.end);
        if edits.is_empty() || planned.edits.iter().all(|(range, _)| range.start >= edited) {
            edits.append(&mut planned.edits);
        }
        anchors.extend(planned.next_item);
        planned_carets.push((caret == primary, planned.caret, planned.moves_out));
    }
    let changes = note.edit(edits)?;
    let placed = |(start, distance): (usize, usize)| {
        Selection::caret(changes.map_offset(start, Bias::Left) + distance)
    };
    let all = |wanted: &dyn Fn(bool) -> bool| {
        let mut chosen = planned_carets
            .iter()
            .filter(|(_, _, moves_out)| wanted(*moves_out))
            .map(|(is_primary, caret, _)| (*is_primary, placed(*caret)))
            .collect::<Vec<_>>();
        chosen.sort_by_key(|(is_primary, _)| !is_primary);
        let mut chosen = chosen.into_iter().map(|(_, caret)| caret);
        chosen.next().map(|first| Selections::new(first, chosen))
    };
    let leaving = all(&|moves_out| moves_out);
    let mut anchors: Vec<_> = anchors
        .into_iter()
        .map(|anchor| changes.map_offset(anchor, Bias::Right))
        .collect();
    let mut selections = all(&|_| true).unwrap_or_else(|| carets.clone());
    if let Some(leaving) = leaving {
        let moved = note.move_out(&leaving)?;
        let changes = note.edit(moved.edits)?;
        for anchor in &mut anchors {
            *anchor = changes.map_offset(*anchor, Bias::Right);
        }
        selections = follow(&selections, &changes);
    }
    anchors.extend(selections.iter().map(|caret| caret.head));
    let selections = note.renumber(anchors, selections)?;
    note.finish(selections)
}

/// Nests the selected items, with everything in them, under the item before them.
pub fn indent(note: Note, selections: &Selections) -> Answer {
    move_items(note, selections, Note::move_in)
}

/// Moves the selected items, with everything in them, out of the item they are in.
pub fn outdent(note: Note, selections: &Selections) -> Answer {
    move_items(note, selections, Note::move_out)
}

fn move_items(
    mut note: Note,
    selections: &Selections,
    plan: impl Fn(&Note, &Selections) -> Result<Moves, CommandError>,
) -> Answer {
    let is_in_code =
        |selection: Selection| selection.is_caret() && note.place(selection.head).is_verbatim();
    if selections.iter().all(is_in_code) {
        return Ok(None);
    }
    let moves = plan(&note, selections)?;
    if !moves.finds_items {
        return Ok(None);
    }
    let changes = note.edit(moves.edits)?;
    let anchors = moves
        .anchors
        .into_iter()
        .map(|anchor| changes.map_offset(anchor, Bias::Right))
        .collect();
    let selections = note.renumber(anchors, follow(selections, &changes))?;
    note.finish(selections)
}

/// What moving items does to the text.
#[derive(Default)]
struct Moves {
    edits: Edits,
    /// Whether the selections touch a list at all.
    finds_items: bool,
    /// Items in the lists that lost or got one.
    anchors: Vec<usize>,
}

/// The lines that selections touch.
struct SelectedLines {
    range: Range<usize>,
    starts: FxHashSet<usize>,
    /// The markers of the items whose text goes on in the first line of a selection.
    markers: FxHashSet<usize>,
}

impl SelectedLines {
    fn new(note: &Note, selections: &Selections) -> Self {
        let mut lines = Self {
            range: 0..0,
            starts: FxHashSet::default(),
            markers: FxHashSet::default(),
        };
        for selection in selections.iter() {
            let place = note.place(selection.range().start);
            let item = place.innermost_item().map(|index| place.levels[index]);
            lines.markers.extend(item.map(|item| item.marker().start));
            for line in note.lines(selection) {
                lines.range = if lines.starts.is_empty() {
                    line.clone()
                } else {
                    lines.range.start.min(line.start)..lines.range.end.max(line.end)
                };
                lines.starts.insert(line.start);
            }
        }
        lines
    }

    fn contains(&self, note: &Note, level: &Level) -> bool {
        let marker = level.marker().start;
        self.markers.contains(&marker) || self.starts.contains(&note.line(marker).start)
    }

    fn touches(&self, section: Section, block: &Block) -> bool {
        let range = section.resolve(block.span);
        range.start <= self.range.end && self.range.start <= range.end
    }
}

impl Note {
    /// Where text at `at` goes when a new line starts there, which is not inside the markers.
    fn after_markers(&self, place: &Place, at: usize) -> usize {
        let line = self.line(at);
        place
            .levels
            .iter()
            .filter(|level| level.marker().start >= line.start)
            .map(|level| self.text_start(level))
            .fold(at, usize::max)
    }

    fn split_line(&self, at: usize, prefix: &str) -> LineBreak {
        let line = self.line(at);
        let rest = &self.source()[at..line.end];
        let gap = blanks(rest);
        let gap = if gap == rest.len() { 0 } else { gap };
        let text = self.line_break().to_owned() + prefix;
        LineBreak {
            caret: (at, text.len()),
            edits: vec![(at..at + gap, text)],
            ..LineBreak::default()
        }
    }

    fn next_line(&self, at: usize) -> Option<LineBreak> {
        let place = self.place(at);
        let line = self.line(at);
        if place.levels.is_empty() {
            return None;
        }
        if self.goes_on_after(&place, &line) {
            return Some(self.split_line(at, &self.content_prefix(&place.levels)));
        }
        let index = place
            .levels
            .iter()
            .rposition(|level| !matches!(level.container, Container::Footnote(_)))?;
        let levels = &place.levels[..=index];
        let level = &levels[index];
        let marker = match level.container {
            Container::Quote(quote) => quote
                .markers
                .iter()
                .map(|marker| level.resolve(*marker))
                .find(|marker| line.start <= marker.start && marker.end <= line.end),
            _ => Some(level.marker()).filter(|marker| line.start <= marker.start),
        };
        let Some(marker) = marker else {
            return Some(self.split_line(at, &self.next_prefix(levels)?));
        };
        if at <= marker.start {
            let above = self.source()[line.start..at].trim_end().to_owned() + self.line_break();
            return Some(LineBreak {
                caret: (line.start, above.len() + at - line.start),
                edits: vec![(line.start..line.start, above)],
                ..LineBreak::default()
            });
        }
        let text_start = match level.container {
            Container::Item { .. } => self.text_start(level),
            _ => marker.end,
        };
        if self.source()[text_start..line.end].trim().is_empty() && self.is_empty(level) {
            return Some(self.leave(levels, &line, at));
        }
        Some(self.split_line(at.max(text_start), &self.next_prefix(levels)?))
    }

    /// Whether the next line belongs to the same verbatim block as this one.
    fn goes_on_after(&self, place: &Place, line: &Range<usize>) -> bool {
        let Some((section, block)) = place.leaf else {
            return false;
        };
        let closing = match &block.kind {
            BlockKind::Code(code) => code.fence.and_then(|fence| fence.closing),
            BlockKind::Math(text) | BlockKind::Comment(text) => Some(text.closing),
            _ => return false,
        };
        closing.is_none_or(|closing| section.resolve(closing).start > line.end)
    }

    /// Whether an item has nothing after its marker. Every line of a quote counts for itself.
    fn is_empty(&self, level: &Level) -> bool {
        let Container::Item { item, .. } = level.container else {
            return true;
        };
        let start = self.text_start(level);
        let end = level.resolve(item.span).end.max(start);
        self.source()[start..end].trim().is_empty()
    }

    /// What a line starts with that goes on after the last of `levels`.
    fn next_prefix(&self, levels: &[Level]) -> Option<String> {
        let level = levels.last()?;
        let mut prefix = self.prefix(levels);
        match level.container {
            Container::Quote(_) => prefix.push_str(&self.quote_marker(level)),
            Container::Item {
                list,
                list_section,
                item,
                index,
            } => {
                let markers = Markers::of(self, list_section, list)?;
                prefix.push_str(&markers.skip(index + 1).next());
                prefix.push_str(self.gap(level));
                if item.task.is_some() {
                    prefix.push_str("[ ] ");
                }
            }
            Container::Footnote(_) => return None,
        }
        Some(prefix)
    }

    /// Ends the list or quote at an empty line of it.
    fn leave(&self, levels: &[Level], line: &Range<usize>, at: usize) -> LineBreak {
        let (Some(level), parent) = (levels.last(), levels.iter().rev().nth(1)) else {
            return LineBreak::default();
        };
        if level.is_item() && parent.is_some_and(Level::is_item) {
            return LineBreak {
                caret: (at, 0),
                moves_out: true,
                ..LineBreak::default()
            };
        }
        let row = self.text().row_at(line.start);
        let has_text = |row: usize| {
            let line = self.text().line_range(row);
            !self.source()[line]
                .trim_matches(['>', ' ', '\t'])
                .is_empty()
        };
        let next_item = match level.container {
            Container::Item {
                list,
                list_section,
                index,
                ..
            } => items(list_section, list).nth(index + 1),
            _ => None,
        };
        let is_first = match level.container {
            Container::Item { index, .. } => index == 0,
            _ => level.marker().start >= line.start,
        };
        let prefix = self.prefix(levels);
        let mut before = String::new();
        if !is_first && row > 0 && has_text(row - 1) {
            before = prefix.trim_end().to_owned() + self.line_break();
        }
        let mut after = String::new();
        if next_item.is_some() && has_text(row + 1) {
            after = self.line_break().to_owned() + prefix.trim_end();
        }
        let text = before + &prefix;
        LineBreak {
            caret: (line.start, text.len()),
            edits: vec![(line.clone(), text + &after)],
            next_item: next_item.map(|level| level.marker().start),
            ..LineBreak::default()
        }
    }

    fn move_in(&self, selections: &Selections) -> Result<Moves, CommandError> {
        let lines = SelectedLines::new(self, selections);
        let mut moves = Moves::default();
        self.visit_lists(&lines, &mut |note, levels, section, list| {
            let mut target = None;
            let mut destination = None::<(String, Markers)>;
            let mut goes_deeper = Vec::new();
            for level in items(section, list) {
                if !lines.contains(note, &level) {
                    target = Some(level);
                    destination = None;
                    goes_deeper.push(level);
                    continue;
                }
                moves.finds_items = true;
                let Some(target) = target else {
                    continue;
                };
                let (prefix, markers) = destination.get_or_insert_with(|| {
                    moves.anchors.push(level.marker().start);
                    note.inside(&with(levels, target), &note.source()[level.marker()])
                });
                let marker = markers.next();
                note.rewrite_item(&with(levels, level), prefix, &marker, &mut moves.edits);
            }
            goes_deeper
        });
        Ok(moves)
    }

    /// Where an item goes that becomes the last one in the last of `levels`: what its line starts
    /// with, and the markers from there on.
    fn inside(&self, levels: &[Level], marker: &str) -> (String, Markers) {
        if let Some((last, markers)) = levels.last().and_then(|level| self.last_inside(level)) {
            return (self.prefix(&with(levels, last)), markers);
        }
        let aligned = self.content_prefix(levels);
        let outer = self.prefix(levels);
        let content = columns(0, &aligned);
        let indented = levels
            .last()
            .and_then(|level| self.indentation_near(level.marker().start))
            .map(|indentation| outer + &indentation)
            .filter(|prefix| (content..content + INDENTATION_ROOM).contains(&columns(0, prefix)));
        (indented.unwrap_or(aligned), Markers::starting_like(marker))
    }

    /// The last item of the list that ends an item, and the markers after it.
    fn last_inside<'a>(&self, level: &Level<'a>) -> Option<(Level<'a>, Markers)> {
        let BlockKind::List(list) = &children(level).last()?.kind else {
            return None;
        };
        let last = items(level.section, list).last()?;
        let count = items(level.section, list).count();
        let markers = Markers::of(self, level.section, list)?;
        Some((last, markers.skip(count)))
    }

    /// What nested lists are indented with, when that is not as far as the text of their parent.
    fn indentation_near(&self, offset: usize) -> Option<String> {
        let document = self.document();
        let before = document.sections_in(0..offset).rev();
        let after = document.sections_in(offset..self.source().len());
        let found = before.chain(after).find_map(|section| {
            let mut blocks = section.blocks().iter();
            blocks.find_map(|block| self.nested_indentation(section, block))
        });
        found.flatten()
    }

    /// `None` when nothing is nested, `Some(None)` when it is aligned with the text around it.
    fn nested_indentation(&self, section: Section, block: &Block) -> Option<Option<String>> {
        let BlockKind::List(list) = &block.kind else {
            return section
                .children(block)
                .find_map(|(section, child)| self.nested_indentation(section, child));
        };
        items(section, list).find_map(|parent| {
            let Container::Item { item, .. } = parent.container else {
                return None;
            };
            let line = self.line(parent.marker().start);
            let outer = &self.source()[line.start..parent.marker().start];
            item.children.iter().find_map(|child| {
                let BlockKind::List(nested) = &child.kind else {
                    return self.nested_indentation(parent.section, child);
                };
                let marker = items(parent.section, nested).next()?.marker();
                let nested_line = self.line(marker.start);
                if nested_line.start == line.start {
                    return self.nested_indentation(parent.section, child);
                }
                let indentation =
                    self.source()[nested_line.start..marker.start].strip_prefix(outer)?;
                let is_aligned = !indentation.contains('\t')
                    && indentation.len() == parent.marker().len() + self.gap(&parent).len();
                Some((!is_aligned).then(|| {
                    let is_tab = indentation.contains('\t');
                    if is_tab { "\t" } else { indentation }.to_owned()
                }))
            })
        })
    }

    fn move_out(&self, selections: &Selections) -> Result<Moves, CommandError> {
        let lines = SelectedLines::new(self, selections);
        let mut moves = Moves::default();
        self.visit_lists(&lines, &mut |note, levels, section, list| {
            let parent = levels.last().filter(|level| level.is_item());
            let mut outer = parent.and_then(|parent| match parent.container {
                Container::Item {
                    list,
                    list_section,
                    index,
                    ..
                } => {
                    let markers = Markers::of(note, list_section, list)?.skip(index + 1);
                    let line = note.line(parent.marker().start).start;
                    Some((note.prefix(levels), markers, line))
                }
                _ => None,
            });
            let mut goes_deeper = Vec::new();
            // The items after one that moves out become its children.
            let mut new_parent = None::<(String, Option<Markers>)>;
            for level in items(section, list) {
                let marker = &note.source()[level.marker()];
                let is_selected = lines.contains(note, &level);
                moves.finds_items |= is_selected;
                let own = with(levels, level);
                if is_selected
                    && let Some((prefix, markers, parent_line)) = &mut outer
                    && *parent_line != note.line(level.marker().start).start
                {
                    let new_marker = markers.next();
                    let content = prefix.clone() + &" ".repeat(new_marker.len()) + note.gap(&level);
                    note.rewrite_item(&own, prefix, &new_marker, &mut moves.edits);
                    if new_parent.is_none() {
                        moves.anchors.push(level.marker().start);
                    }
                    let markers = note.last_inside(&level).map(|(_, markers)| markers);
                    new_parent = Some((content, markers));
                    continue;
                }
                let edited = moves.edits.len();
                if let Some((content, markers)) = &mut new_parent {
                    let markers = markers.get_or_insert_with(|| {
                        moves.anchors.push(level.marker().start);
                        Markers::starting_like(marker)
                    });
                    let prefix = note.prefix(&own);
                    let is_inside = columns(0, &prefix) >= columns(0, content);
                    let prefix = if is_inside { &prefix } else { &*content };
                    note.rewrite_item(&own, prefix, &markers.next(), &mut moves.edits);
                }
                if moves.edits.len() == edited {
                    goes_deeper.push(level);
                }
            }
            goes_deeper
        });
        Ok(moves)
    }

    /// Visits the lists that `lines` touch, outer ones first. `visit` gets the levels around a list
    /// and returns the items whose own lists are visited next.
    fn visit_lists<'a>(
        &'a self,
        lines: &SelectedLines,
        visit: &mut impl FnMut(&'a Self, &[Level<'a>], Section<'a>, &'a List) -> Vec<Level<'a>>,
    ) {
        for section in self.document().sections_in(lines.range.clone()) {
            for block in section.blocks() {
                self.visit_block(lines, &mut Vec::new(), section, block, visit);
            }
        }
    }

    fn visit_block<'a>(
        &'a self,
        lines: &SelectedLines,
        levels: &mut Vec<Level<'a>>,
        section: Section<'a>,
        block: &'a Block,
        visit: &mut impl FnMut(&'a Self, &[Level<'a>], Section<'a>, &'a List) -> Vec<Level<'a>>,
    ) {
        if !lines.touches(section, block) {
            return;
        }
        let inner = match &block.kind {
            BlockKind::List(list) => visit(self, levels, section, list),
            _ => level_at(section, block, &section.resolve(block.span))
                .into_iter()
                .collect(),
        };
        for level in inner {
            levels.push(level);
            for child in children(&level) {
                self.visit_block(lines, levels, level.section, child, visit);
            }
            levels.pop();
        }
    }

    /// Numbers the ordered lists around `anchors` from their first item on.
    fn renumber(
        &mut self,
        mut anchors: Vec<usize>,
        mut selections: Selections,
    ) -> Result<Selections, CommandError> {
        for depth in 0.. {
            let mut edits = Edits::new();
            let mut seen = FxHashSet::default();
            let mut goes_deeper = false;
            for anchor in &anchors {
                let place = self.place(*anchor);
                let mut lists =
                    (0..place.levels.len()).filter(|index| place.levels[*index].is_item());
                let Some(index) = lists.nth(depth) else {
                    continue;
                };
                goes_deeper = true;
                let Container::Item {
                    list, list_section, ..
                } = place.levels[index].container
                else {
                    continue;
                };
                let first = items(list_section, list).next();
                if list.kind == ListKind::Bullet
                    || !first.is_some_and(|first| seen.insert(first.marker().start))
                {
                    continue;
                }
                let Some(mut markers) = Markers::of(self, list_section, list) else {
                    continue;
                };
                for level in items(list_section, list) {
                    let marker = markers.next();
                    if self.source()[level.marker()] != marker {
                        let levels = with(&place.levels[..index], level);
                        self.rewrite_item(&levels, &self.prefix(&levels), &marker, &mut edits);
                    }
                }
            }
            if !goes_deeper {
                break;
            }
            let changes = self.edit(edits)?;
            for anchor in &mut anchors {
                *anchor = changes.map_offset(*anchor, Bias::Right);
            }
            selections = follow(&selections, &changes);
        }
        Ok(selections)
    }
}

fn with<'a>(levels: &[Level<'a>], level: Level<'a>) -> Vec<Level<'a>> {
    let mut levels = levels.to_vec();
    levels.push(level);
    levels
}
