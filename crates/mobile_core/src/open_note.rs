use std::{
    fmt,
    ops::Range,
    sync::{Arc, mpsc::Sender},
    time::Instant,
};

use collab::body_start;
use markdown::{Document, Edit};
use merge::text_edits;
use note_text::{
    LinkTarget, LinkedPlace, Typed,
    code::{code_at, widened},
    commands::{
        Answer, CommandError, Edited, Note, complete_task, delete_fence, insert_newline,
        open_fence, paste_cells, paste_link,
    },
    find_place, is_in_code_block, is_verbatim, link_at, pairs, target_of,
};
use parking_lot::Mutex;
use plugin_looks::texts;
use text::{
    Bias, Buffer, ChangeSet, Closers, EditError, EditKind, FindError, FindOptions, FindQuery,
    PairTarget, Selection, Selections, Snapshot, Transaction, TypedPair, empty_pair_around,
};

use crate::{
    CoreError, NoteLook, NotePatch, Problem, SuggestionChoice, SvgPicture, TypedStart,
    note_commands::{copied, duplicate_lines, insert, insert_rule, replace, run, today},
    note_folds::Folds,
    note_links::NoteLink,
    note_patch::{Added, Button, Moved, Painted, Painter, union},
};

/// The text of a note while a text view of the system shows it. The view draws the source itself,
/// and this says how each part of it looks. Commands, undo and search are also here, so that both
/// systems follow the rules of the desktop.
///
/// Unlike the rest of this crate, its calls belong on the thread of the view. All offsets are in
/// UTF-16 units.
#[derive(uniffi::Object)]
pub struct OpenNote {
    state: Mutex<State>,
}

struct State {
    /// The properties of the note, which the view does not show.
    front: Arc<str>,
    buffer: Buffer,
    /// The text of the buffer in one piece, for the parser.
    source: String,
    document: Document,
    look: Arc<NoteLook>,
    /// `None` while nobody writes in the note, which then shows no syntax.
    cursor: Option<Selection>,
    /// Where the callouts start that are not folded as their source says.
    toggled: Vec<usize>,
    folds: Folds,
    /// What plugins show, in order, without overlaps.
    added: Vec<(Range<usize>, Added)>,
    /// Hears each change of the text, for the plugins.
    watcher: Option<Sender<()>>,
    /// The match that a search is at, whose source shows.
    found: Option<Range<usize>>,
    /// The part with the cursor as the view has it.
    painted: Option<Painted>,
    /// Where code still has the colors of before an edit.
    uncolored: Option<Range<usize>>,
    closers: Closers,
    /// Whether the last thing that happened at the cursor is that somebody typed there.
    is_typing: bool,
    /// How often the text changed.
    version: u32,
    /// The version that the last change by the person here made.
    typed_version: u32,
    /// How often the note started again. The changes of a buffer do not go back beyond that.
    starts: u32,
}

/// The whole text of a note at one moment.
#[derive(Clone)]
pub(crate) struct Shown {
    front: Arc<str>,
    body: Snapshot,
    starts: u32,
    pub typed_version: u32,
}

impl Shown {
    pub fn len(&self) -> usize {
        self.front.len() + self.body.len()
    }

    /// Where a place in the whole text is in the view. A place in the properties is at the start.
    pub fn units(&self, offset: usize) -> u32 {
        let offset = offset.saturating_sub(self.front.len());
        self.body.offset_to_utf16(offset.min(self.body.len())) as u32
    }
}

impl fmt::Display for Shown {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}{}", self.front, self.body)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteRange {
    pub start: u32,
    pub length: u32,
}

/// `length` units from `start` become `text`.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteEdit {
    pub start: u32,
    pub length: u32,
    pub text: String,
}

/// What the view does to show the note again.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NoteUpdate {
    /// What the view does not have yet. All of them are places in its text as it is now, in order,
    /// so the last one goes first.
    pub edits: Vec<NoteEdit>,
    /// Where the cursor goes after the edits, when the view does not have it there already.
    pub cursor: Option<NoteRange>,
    /// Every part that looks different after the edits.
    pub patches: Vec<NotePatch>,
    pub version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct NoteText {
    /// The properties, which come before the text and which the view does not show.
    pub front: String,
    pub text: String,
    pub version: u32,
    /// The version that the last change by the person here made. The later ones came from elsewhere.
    pub typed_version: u32,
}

/// Some lines of a note, for a view that cannot take a long one at once.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct NotePart {
    pub text: String,
    /// How the text looks.
    pub patch: NotePatch,
    /// How much of the note comes after the text.
    pub missing: u32,
}

/// What a key does to two characters that belong together.
enum PairKey {
    Typed(TypedPair),
    /// Both go, where the key deletes one.
    Deleted(Range<usize>),
    /// A fence opens or goes, and the one that closes it too.
    Fence(Edited),
}

/// What a tap on the note did, or what it asks the app to do.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum NoteTap {
    /// It checked a task, or folded a callout without a change of the text.
    Update {
        update: NoteUpdate,
    },
    /// It leads to another place of this note.
    Place {
        start: u32,
    },
    Link {
        link: NoteLink,
    },
}

/// What the cursor is in, which decides the actions above the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum WritingContext {
    Text,
    List,
    Selection,
}

#[uniffi::export]
impl OpenNote {
    /// `text` is all that the file has. The view shows what comes after the properties, and all
    /// offsets are in that part.
    #[uniffi::constructor]
    pub fn new(text: &str, look: Arc<NoteLook>) -> Result<Self, CoreError> {
        let (front, body) = text.split_at(body_start(text));
        Ok(Self {
            state: Mutex::new(State::new(front.into(), body, look, 0)?),
        })
    }

    /// Starts again from the text that the view shows, after the note refused a change. What is on
    /// the screen is what the person wrote, so it wins. Undo does not go back beyond this.
    pub fn restart(&self, shown: &str, cursor: Option<NoteRange>) -> Result<NoteUpdate, CoreError> {
        let mut state = self.state.lock();
        let version = state.version + 1;
        *state = State {
            typed_version: version,
            starts: state.starts + 1,
            watcher: state.watcher.take(),
            ..State::new(state.front.clone(), shown, state.look.clone(), version)?
        };
        state.tell_watcher();
        let text = state.buffer.snapshot();
        state.cursor = cursor.map(|cursor| {
            let range = text.range_from_utf16(&cursor.units());
            Selection::new(range.start, range.end)
        });
        let whole = state.joined(std::iter::once(0..text.len()));
        Ok(NoteUpdate {
            edits: Vec::new(),
            cursor,
            patches: state.paint(whole, &[], None, None),
            version: state.version,
        })
    }

    pub fn text(&self) -> NoteText {
        let state = self.state.lock();
        NoteText {
            front: state.front.to_string(),
            text: state.source.clone(),
            version: state.version,
            typed_version: state.typed_version,
        }
    }

    pub fn length(&self) -> u32 {
        let text = self.state.lock().buffer.snapshot();
        text.offset_to_utf16(text.len()) as u32
    }

    /// The lines from the start of `wanted` to its end. It also takes the rest of the last block,
    /// unless that is much longer.
    pub fn part(&self, wanted: NoteRange) -> NotePart {
        let state = self.state.lock();
        let text = state.buffer.snapshot();
        let wanted = text.range_from_utf16(&wanted.units());
        let painter = state.painter();
        let blocks = painter.around(wanted.clone());
        let end = match blocks.end - wanted.start <= 2 * wanted.len() {
            true => blocks.end,
            false => {
                let rest = &state.source[wanted.end..];
                rest.find('\n')
                    .map_or(text.len(), |line| wanted.end + line + 1)
            }
        };
        NotePart {
            text: state.source[wanted.start..end].to_owned(),
            patch: painter.patch(&painter.look_at(blocks), wanted.start..end),
            missing: (text.offset_to_utf16(text.len()) - text.offset_to_utf16(end)) as u32,
        }
    }

    /// Draws the note with another look from now on. The view asks for all of it again.
    pub fn set_look(&self, look: Arc<NoteLook>) {
        let mut state = self.state.lock();
        state.look = look;
        state.painted = None;
    }

    /// How a part of the note looks, with the whole blocks that it touches.
    pub fn paint(&self, part: NoteRange) -> NotePatch {
        let state = self.state.lock();
        let range = state.buffer.snapshot().range_from_utf16(&part.units());
        let painter = state.painter();
        painter.paint(&painter.look_at(painter.around(range)))
    }

    /// Follows a change that the view already made, and says what else changes because of it, such as
    /// the next marker of a list. It changes nothing more while an input method `is_composing`.
    pub fn edit(&self, edit: NoteEdit, is_composing: bool) -> Result<NoteUpdate, CoreError> {
        let mut state = self.state.lock();
        let text = state.buffer.snapshot();
        let range = state.bytes(edit.start, edit.length)?;
        let shown = range.start..range.start + edit.text.len();
        if !is_composing && let Some(pair) = state.pair_key(&range, &edit.text, state.cursor) {
            let typed = ChangeSet::new(&text, [(range, edit.text.as_str())])?;
            let typed = text.apply(&typed).to_string();
            let mut update = state.follow_pair(pair, shown)?;
            update.edits = difference(&typed, &state.source);
            return Ok(update);
        }
        let (range, inserted) = narrowed(range.start, &text.slice(range), &edit.text);
        let typed = ChangeSet::new(&text, [(range.clone(), inserted)])?;
        let end = range.start + inserted.len();
        let before = state.cursor.unwrap_or(Selection::caret(range.end));
        let is_break = inserted == "\n" && !is_composing && before.range() == range;
        if is_break
            && let Some(edited) = insert_newline(state.note()?, &before.into())?
            && !edited.changes.is_empty()
        {
            let typed = text.apply(&typed).to_string();
            let cursor = edited.selections.primary();
            let mut update =
                state.transact(edited.changes, EditKind::Other, cursor, Some(shown))?;
            update.edits = difference(&typed, &state.source);
            return Ok(update);
        }
        let kind = match inserted.is_empty() {
            true => EditKind::Deleting,
            false => EditKind::Typing,
        };
        let mut update = state.transact(typed, kind, Selection::caret(end), Some(shown))?;
        update.edits.clear();
        update.cursor = None;
        Ok(update)
    }

    /// Whether a key that puts `text` in `part` does more than that because of a pair of characters,
    /// for a view that asks before it changes its text.
    pub fn is_pair_key(&self, part: NoteRange, text: &str) -> bool {
        let state = self.state.lock();
        let Ok(range) = state.bytes(part.start, part.length) else {
            return false;
        };
        let cursor = match text.is_empty() {
            true => Selection::caret(range.end),
            false => Selection::new(range.start, range.end),
        };
        state.pair_key(&range, text, Some(cursor)).is_some()
    }

    /// Follows the cursor, or `None` when the person stops writing. Returns the parts whose syntax
    /// appears or disappears.
    pub fn select(&self, cursor: Option<NoteRange>) -> Vec<NotePatch> {
        let mut state = self.state.lock();
        let text = state.buffer.snapshot();
        let cursor = cursor.map(|cursor| {
            let range = text.range_from_utf16(&cursor.units());
            Selection::new(range.start, range.end)
        });
        if cursor == state.cursor {
            return Vec::new();
        }
        let hidden = cursor.map_or(Vec::new(), |cursor| state.folds.around(&ends(cursor)));
        let cursors = [state.cursor, cursor].into_iter().flatten();
        let ranges = state.joined(cursors.map(|cursor| cursor.range()).chain(hidden.clone()));
        let mut before: Vec<_> = state.painted.take().into_iter().collect();
        before.retain(|painted| ranges.contains(&painted.range));
        let painter = state.painter();
        for range in &ranges {
            if before.iter().all(|painted| painted.range != *range) {
                before.push(painter.look_at(range.clone()));
            }
        }
        state.folds.open(|fold| hidden.contains(fold));
        state.cursor = cursor;
        state.is_typing = false;
        if let Some(cursor) = cursor {
            state.closers.forget_left(&text, &cursor.into());
        }
        state.paint(ranges, &before, None, None)
    }

    /// The Mermaid diagrams in a part of the note that show their source because nobody drew them yet,
    /// without the one that the person writes. They are for [`NoteLook::draw_diagram`].
    pub fn undrawn_diagrams(&self, part: NoteRange) -> Vec<String> {
        let state = self.state.lock();
        let range = state.buffer.snapshot().range_from_utf16(&part.units());
        if state.look.is_source {
            return Vec::new();
        }
        let cursor = state.cursor.map(|cursor| cursor.range());
        let painter = state.painter();
        let diagrams = painter.diagrams(range).filter(|(range, source)| {
            let is_written = (cursor.as_ref())
                .is_some_and(|cursor| cursor.start <= range.end && range.start <= cursor.end);
            !is_written && !state.look.knows_diagram(source)
        });
        diagrams.map(|(_, source)| source).collect()
    }

    /// Shows a diagram from now on, or its source for good when there is no `picture`.
    pub fn show_diagram(&self, source: String, picture: Option<Arc<SvgPicture>>) -> Vec<NotePatch> {
        let mut state = self.state.lock();
        let is_drawn = picture.is_some();
        state.look.keep_diagram(source.clone(), picture);
        if !is_drawn {
            return Vec::new();
        }
        let painter = state.painter();
        let diagrams = painter.diagrams(0..state.source.len());
        let places = diagrams.filter_map(|(range, other)| (other == source).then_some(range));
        let ranges = state.joined(places);
        let patches = ranges
            .iter()
            .map(|range| painter.paint(&painter.look_at(range.clone())));
        let patches = patches.collect();
        let is_known = |painted: &Painted| {
            let known = &painted.range;
            (ranges.iter()).all(|range| range.end <= known.start || known.end <= range.start)
        };
        state.painted = state.painted.take().filter(is_known);
        patches
    }

    /// The colors of long code, which do not come with each letter. The view asks for them when the
    /// person pauses.
    pub fn color(&self) -> Option<NotePatch> {
        let mut state = self.state.lock();
        let uncolored = state.uncolored.take()?;
        let before = state.painted.take();
        let painter = state.painter();
        let painted = painter.look_at(painter.around(uncolored));
        let patch = match &before {
            Some(before) if before.range == painted.range => {
                painter.paint_changes(&painted, before, None, None)
            }
            _ => Some(painter.paint(&painted)),
        };
        state.painted = Some(painted);
        patch
    }

    /// Whether a tap on the character at `offset` is for [`Self::tap`]. Otherwise the cursor just goes
    /// there, as it does into syntax that shows.
    pub fn takes_tap(&self, offset: u32) -> bool {
        let state = self.state.lock();
        let offset = state.buffer.snapshot().offset_from_utf16(offset as usize);
        state.painter().button_at(offset).is_some() || state.follow_link(offset).is_some()
    }

    /// Where the cursor goes after a tap on what stands for the source at `offset`. In a block that is
    /// the end of the first line between its fences, because a letter beside a fence would break it.
    pub fn place_in_source(&self, offset: u32) -> u32 {
        let state = self.state.lock();
        let text = state.buffer.snapshot();
        let place = state
            .painter()
            .first_line_in(text.offset_from_utf16(offset as usize));
        place.map_or(offset, |place| text.offset_to_utf16(place) as u32)
    }

    /// Follows a tap on the character at `offset`. A task stays as it is unless the person `may_change`
    /// the note.
    pub fn tap(&self, offset: u32, may_change: bool) -> Result<Option<NoteTap>, CoreError> {
        let mut state = self.state.lock();
        let offset = state.buffer.snapshot().offset_from_utf16(offset as usize);
        let update = match state.painter().button_at(offset) {
            Some(Button::Checkbox(..)) if !may_change => return Ok(None),
            Some(Button::Checkbox(marker, is_checked)) => {
                let edits = complete_task(&state.source, marker, is_checked, today());
                let changes = ChangeSet::new(&state.buffer.snapshot(), edits)?;
                state.change(changes)?
            }
            Some(Button::Fold(callout)) => state.fold(callout),
            None => return Ok(state.follow_link(offset)),
        };
        Ok(Some(NoteTap::Update { update }))
    }

    /// The code of the block that starts in the line of `offset`.
    pub fn code(&self, offset: u32) -> Option<String> {
        let state = self.state.lock();
        let text = state.buffer.snapshot();
        let block = (state.painter()).code_block_at(text.offset_from_utf16(offset as usize))?;
        code_at(&state.source, &state.document, block)
    }

    /// Runs a command of the app at the cursor. `None` when there is nothing for it to do there.
    pub fn run(&self, command: &str) -> Result<Option<NoteUpdate>, CoreError> {
        let mut state = self.state.lock();
        match command {
            "mobile.undo" => return state.step(Buffer::undo),
            "mobile.redo" => return state.step(Buffer::redo),
            _ => {}
        }
        let Some(cursor) = state.cursor else {
            return Ok(None);
        };
        let answer = match command {
            "mobile.insert-divider" => {
                let line_ending = state.buffer.line_ending();
                insert_rule(&state.buffer.snapshot(), cursor.head, line_ending)
            }
            "editor.duplicate-line" => {
                let line_ending = state.buffer.line_ending();
                duplicate_lines(&state.buffer.snapshot(), cursor, line_ending)
            }
            "mobile.insert-tag" => insert(&state.buffer.snapshot(), cursor, "#", ""),
            "mobile.insert-wikilink" => insert(&state.buffer.snapshot(), cursor, "[[", "]]"),
            _ => run(command, state.note()?, &cursor.into()),
        };
        state.apply(answer)
    }

    /// The text that a command puts on the clipboard. `at` is where the cursor is or was last.
    pub fn copied(&self, command: &str, at: NoteRange) -> Result<Option<String>, CoreError> {
        let state = self.state.lock();
        let text = state.buffer.snapshot();
        let range = text.range_from_utf16(&at.units());
        let at = Selection::new(range.start, range.end);
        Ok(copied(command, &state.note()?, &text, at))
    }

    /// Runs a command that only folds or opens lines, also while nobody writes. `at` is where the
    /// cursor is or was last. `None` when nothing looks different.
    pub fn fold(&self, command: &str, at: NoteRange) -> Option<NoteUpdate> {
        let mut state = self.state.lock();
        let state = &mut *state;
        if state.look.is_source {
            return None;
        }
        let text = state.buffer.snapshot();
        let line = text.line_range(text.row_at(text.offset_from_utf16(at.start as usize)));
        let (source, document) = (&state.source, &state.document);
        let changed = match command {
            "editor.toggle-fold" => state.folds.toggle(source, document, line),
            "editor.unfold-current" => state.folds.open_line(&line),
            "editor.fold-all" => state.folds.fold_all(source, document),
            "editor.unfold-all" => state.folds.open(|_| true),
            _ => return None,
        };
        if changed.is_empty() {
            return None;
        }
        let hiding = (state.cursor).map(|cursor| state.folds.around(&ends(cursor)));
        let moved = hiding.and_then(|folds| folds.iter().map(|fold| fold.start).min());
        Some(state.show_folds(changed, moved))
    }

    /// Opens what hides the text at `offset`, such as a heading.
    pub fn reveal(&self, offset: u32) -> Option<NoteUpdate> {
        let mut state = self.state.lock();
        let offset = state.buffer.snapshot().offset_from_utf16(offset as usize);
        let changed = state.open_around(offset);
        (!changed.is_empty()).then(|| state.show_folds(changed, None))
    }

    /// Shows a match of a search until the next one, or until there is none. What is drawn, such as a
    /// table, has no place for it, so its source shows.
    pub fn show_found(&self, found: Option<NoteRange>) -> Option<NoteUpdate> {
        let mut state = self.state.lock();
        let found = found.map(|found| state.buffer.snapshot().range_from_utf16(&found.units()));
        if found == state.found {
            return None;
        }
        let mut changed = found
            .as_ref()
            .map_or(Vec::new(), |found| state.open_around(found.end));
        changed.extend(found.clone());
        changed.extend(std::mem::replace(&mut state.found, found));
        Some(state.show_folds(changed, None))
    }

    /// Puts a text at the cursor, before the selected one or in its place.
    pub fn insert(&self, text: &str, replaces: bool) -> Result<Option<NoteUpdate>, CoreError> {
        let mut state = self.state.lock();
        let cursor = state.cursor.unwrap_or(Selection::caret(0));
        let snapshot = state.buffer.snapshot();
        let answer = match replaces {
            true => replace(&snapshot, cursor.range(), text.to_owned()),
            false => insert(&snapshot, cursor, text, ""),
        };
        state.apply(answer)
    }

    /// Puts a text from the clipboard in the place of the selected one. The cells of a table go into
    /// cells, and an address makes the selected text a link.
    pub fn paste(&self, text: &str) -> Result<Option<NoteUpdate>, CoreError> {
        let mut state = self.state.lock();
        let Some(cursor) = state.cursor else {
            return Ok(None);
        };
        let snapshot = state.buffer.snapshot();
        let (range, at) = (cursor.range(), cursor.into());
        let note = state.note()?;
        let is_in_line = snapshot.row_at(range.start) == snapshot.row_at(range.end);
        let cells = match is_in_line {
            true => paste_cells(note.clone(), &at, text)?,
            false => None,
        };
        let pasted = match cells {
            Some(cells) => Some(cells),
            None => paste_link(note, &at, text)?,
        };
        let answer = match pasted {
            Some(pasted) => Ok(Some(pasted)),
            None => {
                let text = state.buffer.line_ending().normalize(text);
                replace(&snapshot, range, text)
            }
        };
        state.apply(answer)
    }

    /// What the person types now that suggestions can finish.
    pub fn typed(&self) -> Option<TypedStart> {
        Some(self.state.lock().typed()?.1)
    }

    /// Puts a suggestion in the place of the typed text that it finishes.
    pub fn choose(&self, choice: SuggestionChoice) -> Result<Option<NoteUpdate>, CoreError> {
        let mut state = self.state.lock();
        let Some((range, _)) = state.typed() else {
            return Ok(None);
        };
        let text = state.buffer.snapshot();
        let command = match choice {
            SuggestionChoice::Text { text: chosen } => {
                return state.apply(replace(&text, range, chosen));
            }
            SuggestionChoice::Command { command } => command,
        };
        let cursor = Selection::caret(range.start);
        let removed = ChangeSet::new(&text, [(range, "")])?;
        let rest = text.apply(&removed);
        let document = Document::parse(&rest.to_string())?;
        let note = Note::new(&rest, document, state.buffer.line_ending())?;
        let (changes, cursor) = match run(&command, note, &cursor.into())? {
            Some(edited) => (
                removed.compose(&edited.changes),
                edited.selections.primary(),
            ),
            None => (removed, cursor),
        };
        state
            .transact(changes, EditKind::Other, cursor, None)
            .map(Some)
    }

    /// Takes a text that came from elsewhere, such as the sync. `version` is the last one that whoever
    /// sends it knows. `None` when the person wrote since then: their text has to go into the new one
    /// first. Undo does not take back what others wrote.
    pub fn reload(&self, text: &str, version: u32) -> Result<Option<NoteUpdate>, CoreError> {
        let mut state = self.state.lock();
        if state.version != version {
            return Ok(None);
        }
        let (front, body) = text.split_at(body_start(text));
        let edits = text_edits(&state.source, body);
        state.receive(front, edits).map(Some)
    }

    /// Where a text is in the note, whatever its case.
    pub fn find(&self, text: &str) -> Result<Vec<NoteRange>, CoreError> {
        let snapshot = self.state.lock().buffer.snapshot();
        let Some(query) = FindQuery::new(text, FindOptions::default())? else {
            return Ok(Vec::new());
        };
        let found = query.find(&snapshot, 0);
        let ranges = found.iter().map(|range| snapshot.range_to_utf16(range));
        Ok(ranges.map(NoteRange::from).collect())
    }

    /// Whether the person writes code, which a keyboard must not correct.
    pub fn is_writing_code(&self) -> bool {
        let state = self.state.lock();
        (state.cursor).is_some_and(|cursor| is_in_code_block(&state.document, cursor.head))
    }

    pub fn writing_context(&self) -> WritingContext {
        let state = self.state.lock();
        let Some(cursor) = state.cursor else {
            return WritingContext::Text;
        };
        if !cursor.is_caret() {
            return WritingContext::Selection;
        }
        let text = state.buffer.snapshot();
        let line = text.slice(text.line_range(text.row_at(cursor.head)));
        match is_list_item(&line) {
            true => WritingContext::List,
            false => WritingContext::Text,
        }
    }
}

impl OpenNote {
    pub(crate) fn shown(&self) -> Shown {
        self.state.lock().shown()
    }

    /// Where the person writes, in the whole text.
    pub(crate) fn cursor(&self) -> Option<Selection> {
        let state = self.state.lock();
        let front = state.front.len();
        let cursor = state.cursor?;
        Some(Selection::new(cursor.anchor + front, cursor.head + front))
    }

    /// What leads from an older text to the one of now. All of them are places in the older one.
    pub(crate) fn changes_since(&self, older: &Shown) -> Vec<(Range<usize>, String)> {
        let state = self.state.lock();
        let mut changes = match state.front == older.front {
            true => Vec::new(),
            false => text_edits(&older.front, &state.front),
        };
        let front = older.front.len();
        let moved = |range: &Range<usize>, text| (range.start + front..range.end + front, text);
        if state.starts == older.starts {
            let body = state.buffer.changes_since(&older.body);
            let body = body.edits().iter();
            changes.extend(body.map(|edit| moved(&edit.range, edit.text.to_string())));
        } else {
            let body = text_edits(&older.body.to_string(), &state.source).into_iter();
            changes.extend(body.map(|(range, text)| moved(&range, text)));
        }
        changes
    }

    /// Takes what others did in the whole text, which is `text` after that.
    pub(crate) fn receive(
        &self,
        edits: Vec<(Range<usize>, String)>,
        text: &str,
    ) -> Result<NoteUpdate, CoreError> {
        let mut state = self.state.lock();
        let before = state.front.len();
        let (front, body) = text.split_at(body_start(text));
        let is_in_body = edits.iter().all(|(range, _)| range.start >= before);
        let edits = match is_in_body && *state.front == *front {
            true => {
                let edits = edits.into_iter();
                let moved =
                    edits.map(|(range, text)| (range.start - before..range.end - before, text));
                moved.collect()
            }
            false => text_edits(&state.source, body),
        };
        state.receive(front, edits)
    }
}

/// The text of a note for the plugins that read it.
pub(crate) struct Read {
    pub version: u32,
    /// How much comes before the text that the view shows.
    pub front: usize,
    /// All that the file has.
    pub whole: Snapshot,
    /// What plugins can show in another way, and where it is in the view.
    pub texts: Vec<(Arc<str>, usize)>,
}

impl OpenNote {
    /// Lets `watcher` hear each change of the text from now on.
    pub(crate) fn watch(&self, watcher: Sender<()>) {
        self.state.lock().watcher = Some(watcher);
    }

    pub(crate) fn read_for_plugins(&self) -> Read {
        let state = self.state.lock();
        Read {
            version: state.version,
            front: state.front.len(),
            whole: Buffer::new(&format!("{}{}", state.front, state.source)).snapshot(),
            texts: texts(&state.document, |range| state.source[range].into()),
        }
    }

    /// Shows what plugins found in the text of `version`. Nothing when it changed since then.
    pub(crate) fn show_added(
        &self,
        version: u32,
        added: Vec<(Range<usize>, Added)>,
        folds: Vec<Range<usize>>,
    ) -> Vec<NotePatch> {
        let mut state = self.state.lock();
        let state = &mut *state;
        if state.version != version {
            return Vec::new();
        }
        let text = state.buffer.snapshot();
        let (source, document) = (&state.source, &state.document);
        let mut changed = state.folds.set_added(folds, source, document, &text);
        let before = std::mem::replace(&mut state.added, added);
        changed.extend(only_in(&state.added, &before));
        changed.extend(only_in(&before, &state.added));
        if changed.is_empty() {
            return Vec::new();
        }
        state.show_folds(changed, None).patches
    }
}

/// Where one of two lists has something that the other one does not have there.
fn only_in(one: &[(Range<usize>, Added)], other: &[(Range<usize>, Added)]) -> Vec<Range<usize>> {
    let only = one.iter().filter(|added| {
        let same = other.binary_search_by_key(&added.0.start, |known| known.0.start);
        same.ok().is_none_or(|same| other[same] != **added)
    });
    only.map(|(range, _)| range.clone()).collect()
}

/// Only what differs between two texts at `start`. Keyboards replace the whole word for each letter.
fn narrowed<'a>(start: usize, old: &str, new: &'a str) -> (Range<usize>, &'a str) {
    fn same(pairs: impl Iterator<Item = (char, char)>) -> usize {
        let same = pairs.take_while(|(old, new)| old == new);
        same.map(|(character, _)| character.len_utf8()).sum()
    }
    let before = same(old.chars().zip(new.chars()));
    let (old, new) = (&old[before..], &new[before..]);
    let after = same(old.chars().rev().zip(new.chars().rev()));
    let start = start + before;
    (start..start + old.len() - after, &new[..new.len() - after])
}

fn ends(selection: Selection) -> [usize; 2] {
    [selection.anchor, selection.head]
}

fn is_list_item(line: &str) -> bool {
    let line = line.trim_start();
    let digits = line.trim_start_matches(|character: char| character.is_ascii_digit());
    let markers: &[char] = match digits.len() == line.len() {
        true => &['-', '*', '+'],
        false => &['.', ')'],
    };
    let after = digits.strip_prefix(markers);
    after.is_some_and(|after| after.starts_with([' ', '\t']))
}

impl State {
    fn new(
        front: Arc<str>,
        text: &str,
        look: Arc<NoteLook>,
        version: u32,
    ) -> Result<Self, CoreError> {
        Ok(Self {
            front,
            buffer: Buffer::new(text),
            source: text.to_owned(),
            document: Document::parse(text)?,
            look,
            cursor: None,
            toggled: Vec::new(),
            folds: Folds::default(),
            added: Vec::new(),
            watcher: None,
            found: None,
            painted: None,
            uncolored: None,
            closers: Closers::default(),
            is_typing: false,
            version,
            typed_version: 0,
            starts: 0,
        })
    }

    fn shown(&self) -> Shown {
        Shown {
            front: self.front.clone(),
            body: self.buffer.snapshot(),
            starts: self.starts,
            typed_version: self.typed_version,
        }
    }

    /// Makes changes that came from elsewhere. What the person types stays something to finish as long
    /// as it is the same.
    fn receive(
        &mut self,
        front: &str,
        edits: Vec<(Range<usize>, String)>,
    ) -> Result<NoteUpdate, CoreError> {
        let changes = ChangeSet::new(&self.buffer.snapshot(), edits)?;
        let cursor = self.cursor.map(|cursor| cursor.map(&changes));
        let typed = self.typed().map(|(_, typed)| typed);
        let received = self.buffer.receive(changes)?;
        let has_same_text = received.is_none();
        let mut update = self.follow(received, cursor, None)?;
        if *self.front != *front {
            self.front = front.into();
            self.version += u32::from(has_same_text);
            update.version = self.version;
        }
        self.is_typing = true;
        self.is_typing = typed.is_some() && self.typed().map(|(_, typed)| typed) == typed;
        Ok(update)
    }

    fn bytes(&self, start: u32, length: u32) -> Result<Range<usize>, CoreError> {
        let text = self.buffer.snapshot();
        let units = start as usize..start as usize + length as usize;
        let range = text.range_from_utf16(&units);
        if text.range_to_utf16(&range) == units {
            return Ok(range);
        }
        Err(EditError::OutOfBounds {
            range: units,
            len: text.offset_to_utf16(text.len()),
        }
        .into())
    }

    /// `None` for a key that no pair plays a part in. `range` becomes `text`.
    fn pair_key(
        &self,
        range: &Range<usize>,
        text: &str,
        cursor: Option<Selection>,
    ) -> Option<PairKey> {
        let selection = cursor?;
        let snapshot = self.buffer.snapshot();
        let (range, text) = match selection.is_caret() {
            true => narrowed(range.start, &snapshot.slice(range.clone()), text),
            false => (range.clone(), text),
        };
        let pairs = match is_verbatim(&self.document, range.start) {
            true => pairs::PLAIN,
            false => pairs::MARKDOWN,
        };
        if let Some(edited) = self.fence_key(&selection, &range, text) {
            return Some(PairKey::Fence(edited));
        }
        if text.is_empty() {
            let is_before = selection.is_caret() && selection.head == range.end;
            let pair = empty_pair_around(&snapshot, range.end, pairs).filter(|_| is_before)?;
            return (pair.start == range.start).then_some(PairKey::Deleted(pair));
        }
        let mut typed = text.chars();
        let (Some(typed), None) = (typed.next(), typed.next()) else {
            return None;
        };
        if selection.range() != range {
            return None;
        }
        let target = PairTarget {
            selection,
            range,
            composed_over: None,
            pairs,
        };
        TypedPair::new(&snapshot, typed, [target], 0, &self.closers).map(PairKey::Typed)
    }

    fn fence_key(&self, selection: &Selection, range: &Range<usize>, text: &str) -> Option<Edited> {
        let caret = selection.head;
        if !selection.is_caret() || caret != range.end || caret < 2 {
            return None;
        }
        let snapshot = self.buffer.snapshot();
        let is_behind = |fence: &str| {
            let start = caret.checked_sub(fence.len());
            start.is_some_and(|start| snapshot.slice(start..caret) == fence)
        };
        let answer = match text {
            "`" if range.is_empty() && is_behind("``") => open_fence(self.note().ok()?, caret),
            "" if range.len() == 1 && is_behind("```") => delete_fence(self.note().ok()?, caret),
            _ => return None,
        };
        answer.ok().flatten()
    }

    fn follow_pair(&mut self, pair: PairKey, shown: Range<usize>) -> Result<NoteUpdate, CoreError> {
        let text = self.buffer.snapshot();
        match pair {
            PairKey::Typed(pair) => {
                let changes = ChangeSet::new(&text, pair.edits.iter().cloned())?;
                let cursor = pair.selections.primary();
                let update = self.transact(changes, EditKind::Typing, cursor, Some(shown))?;
                self.closers.add(&pair);
                Ok(update)
            }
            PairKey::Deleted(pair) => {
                let cursor = Selection::caret(pair.start);
                let changes = ChangeSet::new(&text, [(pair, "")])?;
                self.transact(changes, EditKind::Deleting, cursor, Some(shown))
            }
            PairKey::Fence(edited) => {
                let cursor = edited.selections.primary();
                self.transact(edited.changes, EditKind::Other, cursor, Some(shown))
            }
        }
    }

    fn typed(&self) -> Option<(Range<usize>, TypedStart)> {
        let cursor = self
            .cursor
            .filter(|cursor| self.is_typing && cursor.is_caret())?;
        let text = self.buffer.snapshot();
        TypedStart::of(&Typed::new(text, cursor.head, Some(self.document.clone())))
    }

    fn note(&self) -> Result<Note, CommandError> {
        Note::new(
            &self.buffer.snapshot(),
            self.document.clone(),
            self.buffer.line_ending(),
        )
    }

    fn apply(&mut self, answer: Answer) -> Result<Option<NoteUpdate>, CoreError> {
        let Some(edited) = answer? else {
            return Ok(None);
        };
        let cursor = edited.selections.primary();
        self.transact(edited.changes, EditKind::Other, cursor, None)
            .map(Some)
    }

    fn transact(
        &mut self,
        changes: ChangeSet,
        kind: EditKind,
        cursor: Selection,
        typed: Option<Range<usize>>,
    ) -> Result<NoteUpdate, CoreError> {
        let start = changes.edits().first().map_or(0, |edit| edit.range.start);
        let before = self.cursor.unwrap_or(Selection::caret(start));
        let now = Instant::now();
        let edited = self
            .buffer
            .transact(changes, kind, before.into(), cursor.into(), now)?;
        let update = self.follow(edited, Some(cursor), typed)?;
        self.is_typing = true;
        self.typed_version = self.version;
        Ok(update)
    }

    /// Makes a change that is not where the cursor is.
    fn change(&mut self, changes: ChangeSet) -> Result<NoteUpdate, CoreError> {
        let start = changes.edits().first().map_or(0, |edit| edit.range.start);
        let before = self.cursor.unwrap_or(Selection::caret(start));
        let after = before.map(&changes);
        let now = Instant::now();
        let edited =
            (self.buffer).transact(changes, EditKind::Other, before.into(), after.into(), now)?;
        let cursor = self.cursor.map(|_| after);
        let update = self.follow(edited, cursor, None)?;
        self.typed_version = self.version;
        Ok(update)
    }

    fn toggle(&mut self, callout: usize) {
        match self.toggled.iter().position(|other| *other == callout) {
            Some(index) => {
                self.toggled.swap_remove(index);
            }
            None => self.toggled.push(callout),
        }
    }

    fn fold(&mut self, callout: usize) -> NoteUpdate {
        self.toggle(callout);
        let moved = self.painter().gap_at_cursor();
        self.show_folds(Some(callout..callout), moved)
    }

    /// Opens the folds and callouts that hide the text at `offset`, and returns where they were.
    fn open_around(&mut self, offset: usize) -> Vec<Range<usize>> {
        if self.look.is_source {
            return Vec::new();
        }
        let folds = self.folds.around(&[offset]);
        let mut changed = self.folds.open(|fold| folds.contains(fold));
        // A callout is never inside of another one.
        if let Some(callout) = self.painter().folded_callout_around(offset) {
            self.toggle(callout);
            changed.push(callout..callout);
        }
        changed
    }

    /// Shows what opened or folded in `changed`, with the cursor at a place that shows.
    fn show_folds(
        &mut self,
        changed: impl IntoIterator<Item = Range<usize>>,
        moved: Option<usize>,
    ) -> NoteUpdate {
        let moved = moved.map(Selection::caret);
        let ranges = self.joined(
            changed
                .into_iter()
                .chain(moved.map(|cursor| cursor.range())),
        );
        let text = self.buffer.snapshot();
        self.cursor = moved.or(self.cursor);
        NoteUpdate {
            edits: Vec::new(),
            cursor: moved.map(|cursor| text.range_to_utf16(&cursor.range()).into()),
            patches: self.paint(ranges, &[], None, None),
            version: self.version,
        }
    }

    fn tell_watcher(&mut self) {
        let is_gone = |watcher: &mut Sender<()>| watcher.send(()).is_err();
        self.watcher.take_if(is_gone);
    }

    /// The link that a plugin shows at `offset`, unless the person writes there.
    fn added_link(&self, offset: usize) -> Option<NoteLink> {
        let cursor = self.cursor.map(|cursor| cursor.range());
        let is_written = |range: &Range<usize>| {
            (cursor.as_ref())
                .is_some_and(|cursor| cursor.start <= range.end && range.start <= cursor.end)
        };
        let mut added = self.added.iter();
        let (range, added) = added.find(|(range, _)| range.contains(&offset))?;
        let Added::Text(runs) = added else {
            return None;
        };
        let href = runs.iter().find_map(|run| run.href.as_deref());
        let href = href.filter(|_| !is_written(range))?;
        NoteLink::new(&LinkTarget::Destination(href.to_owned()))
    }

    fn follow_link(&self, offset: usize) -> Option<NoteTap> {
        if self.look.is_source {
            return None;
        }
        if let Some(link) = self.added_link(offset) {
            return Some(NoteTap::Link { link });
        }
        let (piece, link) = link_at(&self.source, &self.document, offset)?;
        let range = piece.resolve(link.span);
        let writes_in_it = self.cursor.is_some_and(|cursor| {
            let cursor = cursor.range();
            cursor.start <= range.end && range.start <= cursor.end
        });
        if writes_in_it {
            return None;
        }
        let target = target_of(&self.source, &self.document, piece, link)?;
        let own_place = match LinkedPlace::read(&target) {
            Some(LinkedPlace {
                file: None,
                subpath: Some(subpath),
            }) => find_place(&self.source, &subpath).map(|place| place.start),
            _ => None,
        };
        let place = match target {
            LinkTarget::Footnote { definition, .. } => Some(definition?),
            _ => own_place,
        };
        if let Some(place) = place {
            let start = self.buffer.snapshot().offset_to_utf16(place) as u32;
            return Some(NoteTap::Place { start });
        }
        let link = NoteLink::new(&target)?;
        Some(NoteTap::Link { link })
    }

    fn step(
        &mut self,
        step: fn(&mut Buffer, Instant) -> Option<(Transaction, Selections)>,
    ) -> Result<Option<NoteUpdate>, CoreError> {
        let Some((edited, cursor)) = step(&mut self.buffer, Instant::now()) else {
            return Ok(None);
        };
        let update = self.follow(Some(edited), Some(cursor.primary()), None)?;
        self.typed_version = self.version;
        Ok(Some(update))
    }

    /// Parses again what a change of the buffer touched.
    fn follow(
        &mut self,
        edited: Option<Transaction>,
        cursor: Option<Selection>,
        typed: Option<Range<usize>>,
    ) -> Result<NoteUpdate, CoreError> {
        let mut touched = Vec::new();
        let mut edits = Vec::new();
        let mut moved = None;
        self.is_typing = false;
        if let Some(edited) = edited {
            self.closers.follow(&edited.changes);
            let changes = edited.changes.edits();
            edits.extend(changes.iter().map(|edit| {
                let units = NoteRange::from(edited.before.range_to_utf16(&edit.range));
                NoteEdit {
                    start: units.start,
                    length: units.length,
                    text: edit.text.to_string(),
                }
            }));
            if let (Some(first), Some(last)) = (changes.first(), changes.last()) {
                let replaced = first.range.start..last.range.end;
                let kept = self.source.len() - replaced.end;
                let inserted = replaced.start..edited.after.len() - kept;
                self.source
                    .replace_range(replaced.clone(), &edited.after.slice(inserted.clone()));
                let edit = Edit {
                    range: replaced,
                    inserted: inserted.len(),
                };
                let reparsed = self.document.edit(&self.source, &edit)?;
                moved = Some(Moved {
                    replaced: edit.range,
                    inserted,
                });
                touched.push(reparsed.edited);
                touched.extend(reparsed.referring);
            }
            self.cursor = self.cursor.map(|cursor| cursor.map(&edited.changes));
            for callout in &mut self.toggled {
                *callout = edited.changes.map_offset(*callout, Bias::Right);
            }
            self.uncolored = (self.uncolored.take()).map(|range| widened(&range, &edited.changes));
            self.found = (self.found.take()).map(|range| widened(&range, &edited.changes));
            self.toggled.retain(|callout| {
                (self.source.get(*callout..)).is_some_and(|rest| rest.starts_with("[!"))
            });
            let moved =
                (self.folds).follow(&self.source, &self.document, &edited.after, &edited.changes);
            touched.extend(moved);
            self.added.retain_mut(|(range, _)| {
                let length = range.len();
                let moved = |offset, bias| edited.changes.map_offset(offset, bias);
                *range = moved(range.start, Bias::Right)..moved(range.end, Bias::Left);
                range.len() == length
            });
            self.version += 1;
            self.tell_watcher();
        }
        if let Some(cursor) = cursor {
            let hidden = self.folds.around(&ends(cursor));
            touched.extend(self.folds.open(|fold| hidden.contains(fold)));
        }
        let left = std::mem::replace(&mut self.cursor, cursor);
        let cursors = self.parts([left, cursor].into_iter().flatten());
        let ranges = self.joined(touched.into_iter().chain(cursors));
        let text = self.buffer.snapshot();
        let before = self.painted.take();
        Ok(NoteUpdate {
            edits,
            cursor: cursor.map(|cursor| text.range_to_utf16(&cursor.range()).into()),
            patches: self.paint(ranges, before.as_slice(), moved.as_ref(), typed),
            version: self.version,
        })
    }

    fn painter(&self) -> Painter<'_> {
        Painter {
            source: &self.source,
            text: self.buffer.snapshot(),
            document: &self.document,
            look: &self.look,
            toggled: &self.toggled,
            folds: &self.folds,
            added: &self.added,
            cursor: self.cursor.map(|cursor| cursor.range()),
            found: self.found.as_ref(),
        }
    }

    /// The blocks that selections touch, where syntax can appear or disappear.
    fn parts(&self, selections: impl Iterator<Item = Selection>) -> Vec<Range<usize>> {
        self.joined(selections.map(|selection| selection.range()))
    }

    /// The blocks that `ranges` touch, each once.
    fn joined(&self, ranges: impl Iterator<Item = Range<usize>>) -> Vec<Range<usize>> {
        let painter = self.painter();
        let mut ranges: Vec<_> = ranges.map(|range| painter.around(range)).collect();
        ranges.sort_by_key(|range| range.start);
        ranges.dedup_by(|next, last| {
            let overlaps = next.start < last.end || next.start == last.start;
            if overlaps {
                last.end = last.end.max(next.end);
            }
            overlaps
        });
        ranges
    }

    /// Paints `ranges`, or only what changed in those that `before` has. The view lost the looks of
    /// what was `typed`, also where the text is the same as before.
    fn paint(
        &mut self,
        ranges: Vec<Range<usize>>,
        before: &[Painted],
        moved: Option<&Moved>,
        typed: Option<Range<usize>>,
    ) -> Vec<NotePatch> {
        let painter = self.painter();
        let same = moved.cloned().unwrap_or_default();
        let mut parts = Vec::new();
        for range in ranges {
            let known = before.iter().find_map(|before| {
                let known = same.range(&before.range);
                let is_inside = range.start <= known.start && known.end <= range.end;
                let is_whole = || known == range || painter.has_whole_pieces(&known);
                (is_inside && is_whole()).then_some((known, before))
            });
            match known {
                Some((known, before)) => parts.extend([
                    (range.start..known.start, None),
                    (known.clone(), Some(before)),
                    (known.end..range.end, None),
                ]),
                None => parts.push((range, None)),
            }
        }
        let mut patches = Vec::new();
        let mut painted = Vec::new();
        let mut uncolored = self.uncolored.clone();
        for (range, before) in parts {
            if range.is_empty() {
                continue;
            }
            painted.push(match before {
                Some(before) => {
                    let (part, is_colored) = painter.look_again(range.clone(), before, moved);
                    if !is_colored {
                        uncolored = uncolored.into_iter().chain([range]).reduce(union);
                    }
                    patches.extend(painter.paint_changes(&part, before, moved, typed.clone()));
                    part
                }
                None => {
                    let part = painter.look_at(range);
                    patches.push(painter.paint(&part));
                    part
                }
            });
        }
        let at = self.cursor.map_or(0, |cursor| cursor.head);
        self.painted = painted.into_iter().rfind(|part| part.range.start <= at);
        self.uncolored = uncolored;
        patches
    }
}

/// The edit that turns `old` into `new`, without what both have at their ends.
fn difference(old: &str, new: &str) -> Vec<NoteEdit> {
    if old == new {
        return Vec::new();
    }
    let same = old.chars().zip(new.chars()).take_while(|(a, b)| a == b);
    let start = same.map(|(character, _)| character.len_utf8()).sum();
    let (old_rest, new_rest) = (&old[start..], &new[start..]);
    let same = old_rest.chars().rev().zip(new_rest.chars().rev());
    let same = same.take_while(|(a, b)| a == b);
    let end: usize = same.map(|(character, _)| character.len_utf8()).sum();
    let units = |text: &str| text.encode_utf16().count() as u32;
    vec![NoteEdit {
        start: units(&old[..start]),
        length: units(&old_rest[..old_rest.len() - end]),
        text: new_rest[..new_rest.len() - end].to_owned(),
    }]
}

impl NoteRange {
    fn units(self) -> Range<usize> {
        let start = self.start as usize;
        start..start + self.length as usize
    }
}

impl From<Range<usize>> for NoteRange {
    fn from(units: Range<usize>) -> Self {
        Self {
            start: units.start as u32,
            length: units.len() as u32,
        }
    }
}

macro_rules! note_errors {
    ($($error:ty),*) => {$(
        impl From<$error> for CoreError {
            fn from(error: $error) -> Self {
                Self::new(Problem::Other, &error)
            }
        }
    )*};
}
note_errors!(markdown::Error, EditError, CommandError, FindError);

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::{NoteSpan, SpanContent};

    const NOTE: &str = "# Café 🍵 **plan**\n\nSome *text* with a [link](https://a.b) and `code`.\n\n\
        - one\n  - [ ] two 🥝\n  - [x] **three**\n1. first\n\n> [!tip]- Title\n> quoted ~~old~~\n\n\
        ```rust\nfn main() {}\n```\n\nTitle\n===\n\n| a | b |\n|---|---|\n| ![x](y.png) | [[z]] |\n\n---\n\
        > $x^2$ and\n> $$\n> \\frac{a}{b}\n> $$\n\n```pitaya-draw\n{\n}\n```\nend";

    fn look() -> Arc<NoteLook> {
        Arc::new(NoteLook::new("{}", None, false, false, "[]"))
    }

    /// A text view that does what it is told and nothing else.
    struct View {
        note: OpenNote,
        units: Vec<u16>,
        /// The style and the content of each unit, and the style of its line.
        looks: Vec<Option<(u32, SpanContent, u32)>>,
        version: u32,
    }

    impl View {
        fn new(text: &str) -> Self {
            let note = OpenNote::new(text, look()).unwrap();
            let units: Vec<_> = text.encode_utf16().collect();
            let mut view = Self {
                looks: vec![None; units.len()],
                units,
                version: 0,
                note,
            };
            view.paint(&view.whole());
            view
        }

        fn whole(&self) -> NotePatch {
            self.note.paint(NoteRange::from(0..self.units.len()))
        }

        fn change(&mut self, edit: &NoteEdit) {
            let start = edit.start as usize;
            let range = start..start + edit.length as usize;
            let new: Vec<_> = edit.text.encode_utf16().collect();
            self.looks.splice(range.clone(), vec![None; new.len()]);
            self.units.splice(range, new);
        }

        fn paint(&mut self, patch: &NotePatch) {
            let mut at = patch.start as usize;
            for span in &patch.spans {
                let end = at + span.length as usize;
                self.looks[at..end].fill(Some((span.style, span.content, 0)));
                at = end;
            }
            assert_eq!(at, (patch.start + patch.length) as usize);
            for lines in &patch.lines {
                let start = lines.start as usize;
                for look in &mut self.looks[start..start + lines.length as usize] {
                    look.as_mut().unwrap().2 = lines.style;
                }
            }
        }

        fn follow(&mut self, update: &NoteUpdate) {
            for edit in update.edits.iter().rev() {
                self.change(edit);
            }
            for patch in &update.patches {
                self.paint(patch);
            }
            self.version = update.version;
        }

        fn type_at(&mut self, range: Range<usize>, text: &str) {
            let edit = NoteEdit {
                start: range.start as u32,
                length: range.len() as u32,
                text: text.to_owned(),
            };
            self.change(&edit);
            let update = self.note.edit(edit, false).unwrap();
            self.follow(&update);
        }

        fn select(&mut self, cursor: Option<Range<usize>>) {
            for patch in self.note.select(cursor.map(NoteRange::from)) {
                self.paint(&patch);
            }
        }

        fn run(&mut self, command: &str) {
            if let Some(update) = self.note.run(command).unwrap() {
                self.follow(&update);
            }
        }

        fn tap(&mut self, offset: usize) -> Option<NoteTap> {
            let tap = self.note.tap(offset as u32, true).unwrap();
            if let Some(NoteTap::Update { update }) = &tap {
                self.follow(update);
            }
            tap
        }

        /// Taps where `text` starts.
        fn tap_on(&mut self, text: &str) -> Option<NoteTap> {
            let all = self.text();
            self.tap(all[..all.find(text).unwrap()].encode_utf16().count())
        }

        fn text(&self) -> String {
            String::from_utf16(&self.units).unwrap()
        }

        fn check(&self) {
            assert_eq!(self.text(), self.note.text().text);
            let mut whole = Self {
                looks: vec![None; self.units.len()],
                units: self.units.clone(),
                version: 0,
                note: OpenNote::new("", look()).unwrap(),
            };
            whole.paint(&self.whole());
            let pairs = whole.looks.iter().zip(&self.looks);
            let other = pairs.enumerate().find(|(_, (whole, own))| whole != own);
            assert_eq!(other, None, "{:?}", self.text());
        }
    }

    #[test]
    fn a_text_goes_to_the_start_of_a_note_that_nobody_touched() {
        let mut view = View::new("one 🥝");
        let update = view.note.insert("two ", false).unwrap().unwrap();
        view.follow(&update);
        assert_eq!(String::from_utf16(&view.units).unwrap(), "two one 🥝");
        assert_eq!(view.note.text().text, "two one 🥝");
    }

    #[test]
    fn a_view_that_follows_the_updates_has_the_text_and_the_look_of_the_note() {
        const TYPED: [&str; 14] = [
            "a", "\n", "\n", " ", "*", "`", "```\n", "- ", "> ", "#", "", "é🥝", "[", "\n\n",
        ];
        const COMMANDS: [&str; 12] = [
            "format.bold",
            "format.link",
            "format.heading-1",
            "format.task-list",
            "format.ordered-list",
            "format.blockquote",
            "format.code-block",
            "mobile.indent",
            "mobile.insert-divider",
            "mobile.undo",
            "mobile.undo",
            "mobile.redo",
        ];
        let mut view = View::new(NOTE);
        let mut state: u64 = 7;
        let mut random = |limit: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % limit.max(1)
        };
        for step in 0..300 {
            if view.units.len() > 1200 {
                let text = NOTE.encode_utf16().count();
                view.type_at(text..view.units.len(), "");
            }
            let is_inside = |view: &View, at: usize| {
                view.units
                    .get(at)
                    .is_some_and(|unit| (0xdc00..0xe000).contains(unit))
            };
            let mut ends = [random(view.units.len() + 1), 0];
            ends[1] = (ends[0] + random(6)).min(view.units.len());
            let [start, end] = ends.map(|end| end + usize::from(is_inside(&view, end)));
            let cursor = start..if random(3) == 0 { end } else { start };
            view.select(Some(cursor.clone()));
            view.check();
            match random(6) {
                5 => drop(view.tap(start)),
                0 | 1 => view.type_at(cursor, TYPED[random(TYPED.len())]),
                2 => view.type_at(start..end, TYPED[random(TYPED.len())]),
                3 => view.run(COMMANDS[random(COMMANDS.len())]),
                _ if step % 2 == 0 => view.select(None),
                _ => {
                    let text = view.text().replacen("text", "words\nand more", 1);
                    let update = view.note.reload(&text, view.version).unwrap().unwrap();
                    view.follow(&update);
                }
            }
            view.check();
        }
    }

    #[test]
    fn a_letter_in_a_block_of_code_paints_only_what_it_changes() {
        let code = "let a = 1;\n".repeat(40);
        let mut view = View::new(&format!("```rust\n{code}```\n"));
        let at = "```rust\n".len() + 11 * 20;
        view.select(Some(at..at));
        let typed = |view: &mut View, at: usize, text: &str| {
            let edit = NoteEdit {
                start: at as u32,
                length: 0,
                text: text.to_owned(),
            };
            view.change(&edit);
            let update = view.note.edit(edit, true).unwrap();
            view.follow(&update);
            view.check();
            update.patches.iter().map(|patch| patch.length).sum::<u32>()
        };
        assert!(typed(&mut view, at, "/") < 30);
        view.type_at(at..at + 1, "/");
        view.check();
        assert!(typed(&mut view, at + 1, "*") > 200);
    }

    #[test]
    fn long_code_gets_its_colors_after_the_letter() {
        let code = "let a = 1;\n".repeat(1_000);
        let mut view = View::new(&format!("one\n\n```rust\n{code}```\n"));
        let at = "one\n\n```rust\n".len() + 11 * 500;
        view.select(Some(at..at));
        for (at, text) in [(at, "/"), (at + 1, "*")] {
            let edit = NoteEdit {
                start: at as u32,
                length: 0,
                text: text.to_owned(),
            };
            view.change(&edit);
            let update = view.note.edit(edit, true).unwrap();
            assert!(update.patches.iter().all(|patch| patch.length < 30));
            view.follow(&update);
        }
        view.select(Some(1..1));
        let colors = view.note.color().unwrap();
        view.paint(&colors);
        view.check();
        assert_eq!(view.note.color(), None);
    }

    #[test]
    fn each_picture_shows_until_the_cursor_is_in_its_source() {
        let source = "![a](b.png)![a](b.png)\n![[c.png|300]] and ![[note]]";
        let view = View::new(source);
        let embeds = |patch: &NotePatch| {
            let spans = patch.spans.iter();
            let embeds = spans.filter(|span| matches!(span.content, SpanContent::Embed { .. }));
            embeds.map(|span| span.length).collect::<Vec<_>>()
        };
        assert_eq!(embeds(&view.whole()), [11, 11, 14, 9]);

        let inside = source.find("c.png").unwrap();
        view.note.select(Some(NoteRange::from(inside..inside)));
        assert_eq!(embeds(&view.whole()), [11, 11, 9]);
    }

    #[test]
    fn a_formula_shows_in_its_first_line_and_a_broken_one_keeps_its_source() {
        let source = "$x^2$ $\\frac{$\n\n$$\n\\sqrt{2}\n$$\nend";
        let mut view = View::new(source);
        let content = |view: &View, text: &str| {
            let at = source.find(text).unwrap();
            view.looks[at].unwrap().1
        };
        let is_embed = |content| matches!(content, SpanContent::Embed { .. });
        assert!(is_embed(content(&view, "x^2")));
        assert!(!is_embed(content(&view, "frac")));
        assert!(is_embed(content(&view, "$$")));
        assert_eq!(content(&view, "sqrt"), SpanContent::Hidden);

        let inside = source.find("sqrt").unwrap();
        view.select(Some(inside..inside));
        view.check();
        assert_ne!(content(&view, "sqrt"), SpanContent::Hidden);
        assert!(!is_embed(content(&view, "$$")));
    }

    #[test]
    fn a_callout_that_ends_with_a_table_has_its_end() {
        let box_of = |source: &str, text: &str| {
            let view = View::new(source);
            let (_, _, line) = view.looks[source.find(text).unwrap()].unwrap();
            view.note.state.lock().look.line_styles(line)[0]
                .boxes
                .clone()
        };
        let table = box_of("> [!tip] a\n> | b |\n> |---|\n> | c |\n\nend", "| b");
        assert_eq!(table, box_of("> [!tip] a\n> b", "b"));
        assert_ne!(table, box_of("> [!tip] a\n> b\n> c", "b"));
    }

    #[test]
    fn a_table_shows_its_cells_until_the_cursor_is_in_it() {
        let source = "é\n\n| a | **b** |\n|:-:|--:|\n| x \\| y | $z$ | too many |\n| ![[p.png\\|60]] |\n\nend";
        let mut view = View::new(source);
        let at = source
            .encode_utf16()
            .take_while(|unit| *unit != 0x7c)
            .count();
        let Some((_, SpanContent::Embed { number }, _)) = view.looks[at] else {
            panic!("the table is not drawn");
        };
        let embed = &view.note.state.lock().look.embeds(number)[0];
        let crate::EmbedContent::Table { table } = &embed.content else {
            panic!("{embed:?} is no table");
        };
        let row = |row: usize| {
            let cells = table.rows[row].cells.iter();
            cells
                .map(|cell| (cell.start, cell.text.as_str()))
                .collect::<Vec<_>>()
        };
        assert_eq!(row(0), [(2, "a"), (6, "**b**")]);
        assert_eq!(row(1), [(26, "x \\| y"), (35, "$z$")]);
        assert_eq!(row(2).len(), 2);
        assert_eq!(table.rows[2].cells[0].spans.len(), 1);
        let bold = &table.rows[0].cells[1].spans;
        assert_eq!(
            bold.iter().map(|span| span.length).collect::<Vec<_>>(),
            [2, 1, 2]
        );
        assert_eq!(bold[0].content, SpanContent::Hidden);
        let drawn = table.rows[1].cells[1].spans[0].content;
        assert!(matches!(drawn, SpanContent::Embed { .. }));

        view.select(Some(at..at));
        view.check();
        assert_eq!(view.looks[at].unwrap().1, SpanContent::Text);
    }

    #[test]
    fn a_diagram_shows_its_source_until_it_is_drawn() {
        let diagram = "```mermaid\nflowchart TD\nA[Café] --> B\n```";
        let broken = "```mermaid\nflowchart TD\nA -->\n```";
        let mut view = View::new(&format!(
            "é\n\n{diagram}\n\n{broken}\n\n> {}\n",
            diagram.replace('\n', "\n> ")
        ));
        let look = view.note.state.lock().look.clone();
        let whole = NoteRange::from(0..view.units.len());
        assert_eq!(view.looks[14].unwrap().1, SpanContent::Text);
        view.select(Some(5..5));
        for source in view.note.undrawn_diagrams(whole) {
            let picture = look.draw_diagram(&source);
            for patch in view.note.show_diagram(source, picture) {
                view.paint(&patch);
            }
            view.check();
        }
        assert_eq!(view.looks[14].unwrap().1, SpanContent::Text);
        let place = 3 + "```mermaid\nflowchart TD".len() as u32;
        assert_eq!(view.note.place_in_source(3), place);
        assert_eq!(view.note.place_in_source(0), 0);
        view.select(None);
        view.check();
        let at = |text: &str| {
            let text = view.text().split(text).next().unwrap().to_owned();
            text.encode_utf16().count()
        };
        assert!(matches!(
            view.looks[3].unwrap().1,
            SpanContent::Embed { .. }
        ));
        assert!(matches!(
            view.looks[at("> ```") + 2].unwrap().1,
            SpanContent::Embed { .. }
        ));
        assert_eq!(view.looks[at("A -->\n")].unwrap().1, SpanContent::Text);
        assert_eq!(view.note.undrawn_diagrams(whole), Vec::<String>::new());
    }

    #[test]
    fn a_match_opens_only_a_callout_that_is_folded() {
        for (text, opened) in [
            ("> [!tip]- A %%b\n> two%%", vec![2]),
            ("> [!tip]+ A %%b\n> two%%", vec![]),
        ] {
            let view = View::new(text);
            let mut state = view.note.state.lock();
            state.open_around(text.find("two").unwrap() + 1);
            assert_eq!(state.toggled, opened);
        }
    }

    #[test]
    fn a_tap_checks_a_task_folds_a_callout_and_follows_a_link() {
        let mut view = View::new(
            "é\n- [ ] one 🔁 every day 📅 2027-01-31\n- [x] two\n\n> [!tip]- Title\n> body\n\n\
            [[Plan#Next|plan]] [up](#%C3%A9) #tag [web](https://a.b) [[#Last]]\n\n# Last\n```rust\nlet a;\n```",
        );
        let hidden = |view: &View| {
            let body = view.text().find("> body").unwrap();
            let body = view.text()[..body].encode_utf16().count();
            view.looks[body + 2].unwrap().1 == SpanContent::Hidden
        };
        assert!(hidden(&view));
        view.tap_on("Title");
        view.check();
        assert!(!hidden(&view));
        let body = view.text().find("body").unwrap();
        let body = view.text()[..body].encode_utf16().count();
        view.select(Some(body..body));
        let Some(NoteTap::Update { update }) = view.tap_on("[!tip]") else {
            panic!("the callout did not fold");
        };
        assert!(
            update
                .cursor
                .is_some_and(|cursor| cursor.start < body as u32)
        );
        view.check();
        assert!(hidden(&view));
        view.select(None);

        view.tap_on("[x]");
        view.tap_on("[ ] one");
        view.check();
        assert!(view.text().contains("- [ ] one 🔁 every day 📅 "));
        assert!(!view.text().contains("2027-01-31"));
        assert!(view.text().contains("- [ ] two"));
        view.run("mobile.undo");
        view.check();
        assert!(view.text().contains("📅 2027-01-31\n- [ ] two"));

        let file = |target: &str| NoteTap::Link {
            link: NoteLink::File {
                target: target.to_owned(),
                is_wiki: true,
            },
        };
        assert_eq!(view.tap_on("plan]]"), Some(file("Plan#Next")));
        assert!(matches!(view.tap_on("Last]]"), Some(NoteTap::Place { .. })));
        assert!(matches!(
            view.tap_on("web]"),
            Some(NoteTap::Link {
                link: NoteLink::Web { .. }
            })
        ));
        let link = view.text().find("plan]]").unwrap();
        let link = view.text()[..link].encode_utf16().count();
        view.select(Some(link..link));
        assert_eq!(view.tap_on("plan]]"), None);

        let fence = view.text().find("```rust").unwrap();
        let fence = view.text()[..fence].encode_utf16().count();
        assert_eq!(view.note.code(fence as u32).as_deref(), Some("let a;"));
    }

    #[test]
    fn the_parts_of_a_note_make_the_whole_note() {
        let long_list = "- one **item** of a long list 🍵\n".repeat(40);
        let mut view = View::new(&format!("{NOTE}\n\n{long_list}\n{NOTE}"));
        let whole = std::mem::take(&mut view.units);
        loop {
            let start = view.units.len();
            let part = view.note.part(NoteRange::from(start..start + 100));
            view.units.extend(part.text.encode_utf16());
            assert_eq!(whole.len() - view.units.len(), part.missing as usize);
            assert!(view.units.len() - start <= 200);
            if part.missing == 0 {
                break;
            }
        }
        assert_eq!(view.units, whole);
    }

    #[test]
    fn brackets_and_quotes_come_in_pairs() {
        let mut view = View::new("é word\n");
        let mut type_key = |range: Range<usize>, key: &str| {
            view.select(Some(range.clone()));
            view.type_at(range, key);
            view.check();
            let cursor = view.note.state.lock().cursor.unwrap().range();
            (view.text(), cursor)
        };
        assert_eq!(type_key(2..6, "("), ("é (word)\n".into(), 4..8));
        assert_eq!(type_key(3..7, "*"), ("é (*word*)\n".into(), 5..9));
        assert_eq!(type_key(10..10, "["), ("é (*word*)[]\n".into(), 12..12));
        assert_eq!(type_key(11..11, "]"), ("é (*word*)[]\n".into(), 13..13));
        assert_eq!(type_key(12..12, "\""), ("é (*word*)[]\"\n".into(), 14..14));
    }

    #[test]
    fn one_key_deletes_an_empty_pair() {
        let mut view = View::new("a \n");
        view.select(Some(2..2));
        view.type_at(2..2, "(");
        assert_eq!(view.text(), "a ()\n");
        assert!(view.note.is_pair_key(NoteRange::from(2..3), ""));
        view.type_at(2..3, "");
        view.check();
        assert_eq!(view.text(), "a \n");
    }

    #[test]
    fn a_fence_closes_the_block_that_it_opens() {
        let mut view = View::new("> a\n> \n\nnext");
        for at in 6..9 {
            view.select(Some(at..at));
            view.type_at(at..at, "`");
            view.check();
        }
        assert_eq!(view.text(), "> a\n> ```\n> ```\n\nnext");
        assert!(view.note.is_writing_code());
        view.type_at(9..9, "js");
        view.check();
        assert_eq!(view.text(), "> a\n> ```js\n> ```\n\nnext");
        view.type_at(9..11, "");
        view.select(Some(9..9));
        view.type_at(8..9, "");
        view.check();
        assert_eq!(view.text(), "> a\n> ``\n\nnext");
        assert!(!view.note.is_writing_code());
    }

    #[test]
    fn a_fence_that_closes_a_block_adds_no_other() {
        let mut view = View::new("```\nlet\n``");
        view.select(Some(10..10));
        view.type_at(10..10, "`");
        view.check();
        assert_eq!(view.text(), "```\nlet\n```");
    }

    #[test]
    fn a_suggestion_takes_the_place_of_what_it_finishes_as_one_step() {
        let mut view = View::new("é and ");
        for (index, key) in ["[", "[", "p"].into_iter().enumerate() {
            view.select(Some(6 + index..6 + index));
            view.type_at(6 + index..6 + index, key);
        }
        assert_eq!(view.text(), "é and [[p]]");
        let target = "p".to_owned();
        assert_eq!(view.note.typed(), Some(TypedStart::Link { target }));
        let choose = |view: &mut View, choice| {
            let update = view.note.choose(choice).unwrap().unwrap();
            view.follow(&update);
            view.check();
        };
        let text = "[[Plan]]".to_owned();
        choose(&mut view, SuggestionChoice::Text { text });
        assert_eq!(view.text(), "é and [[Plan]]");
        assert_eq!(view.note.typed(), None);

        view.type_at(14..14, " /");
        view.type_at(16..16, "h");
        let query = "h".to_owned();
        assert_eq!(view.note.typed(), Some(TypedStart::Command { query }));
        let command = "format.heading-2".to_owned();
        choose(&mut view, SuggestionChoice::Command { command });
        assert_eq!(view.text(), "## é and [[Plan]] ");
        view.run("mobile.undo");
        assert_eq!(view.text(), "é and [[Plan]] /h");
        view.select(Some(3..3));
        assert_eq!(view.note.typed(), None);
    }

    #[test]
    fn an_address_makes_the_selected_text_a_link() {
        let mut view = View::new("see word here");
        let paste = |view: &mut View, range: Range<usize>, text: &str| {
            view.select(Some(range));
            let update = view.note.paste(text).unwrap().unwrap();
            view.follow(&update);
            view.check();
        };
        paste(&mut view, 4..8, "https://a.b");
        assert_eq!(view.text(), "see [word](https://a.b) here");
        paste(&mut view, 24..28, "one\r\ntwo");
        assert_eq!(view.text(), "see [word](https://a.b) one\ntwo");
    }

    #[test]
    fn a_keyboard_that_replaces_the_word_for_each_letter_types_one_letter() {
        let mut view = View::new("one h");
        view.select(Some(5..5));
        for word in ["he", "hel", "hell"] {
            view.type_at(4..view.units.len(), word);
        }
        view.type_at(4..8, "help");
        view.check();
        assert_eq!(view.text(), "one help");
        view.run("mobile.undo");
        view.check();
        assert_eq!(view.text(), "one h");
    }

    #[test]
    fn a_text_from_elsewhere_waits_for_what_the_person_typed_and_outlives_undo() {
        let mut view = View::new("one\ntwo\n");
        view.select(Some(3..3));
        view.type_at(3..3, "!");
        assert_eq!(view.note.reload("one\nother\n", 0).unwrap(), None);
        assert_eq!(view.note.text().text, "one!\ntwo\n");

        let joined = view.note.reload("zero\none!\nother\n", view.version);
        view.follow(&joined.unwrap().unwrap());
        view.run("mobile.undo");
        view.check();
        assert_eq!(view.text(), "zero\none\nother\n");
    }

    #[test]
    fn a_note_that_refuses_a_change_starts_again_from_the_text_of_the_screen() {
        let mut view = View::new("one 🍵\nother");
        let refused = NoteEdit {
            start: 5,
            length: 1,
            text: String::new(),
        };
        assert!(view.note.edit(refused, false).is_err());

        view.change(&NoteEdit {
            start: 4,
            length: 2,
            text: "**tea**".to_owned(),
        });
        let cursor = Some(NoteRange::from(11..11));
        let update = view.note.restart(&view.text(), cursor).unwrap();
        assert!(update.version > view.version);
        view.follow(&update);
        view.check();
        view.type_at(11..11, "!");
        view.check();
        assert_eq!(view.text(), "one **tea**!\nother");
    }

    #[test]
    fn enter_goes_on_with_a_list_unless_a_word_is_composed() {
        let mut view = View::new("- [ ] one");
        view.select(Some(9..9));
        view.type_at(9..9, "\n");
        assert_eq!(view.text(), "- [ ] one\n- [ ] ");
        view.run("mobile.undo");
        assert_eq!(view.text(), "- [ ] one");

        let edit = NoteEdit {
            start: 9,
            length: 0,
            text: "\n".to_owned(),
        };
        let update = view.note.edit(edit, true).unwrap();
        assert_eq!(update.edits, []);
    }

    #[test]
    fn a_match_in_something_drawn_shows_its_source_until_the_next_one() {
        let text = "one\n\n| mango | b |\n| --- | --- |\n| c | mango |\n\n$$\nmango\n$$\n\nend\n";
        let mut view = View::new(text);
        let shows = |view: &View, place: NoteRange| {
            let (_, content, _) = view.looks[place.start as usize].unwrap();
            content == SpanContent::Text
        };
        let matches = view.note.find("mango").unwrap();
        for current in &matches {
            let update = view.note.show_found(Some(*current)).unwrap();
            view.follow(&update);
            view.check();
            let is_table = current.start < matches[2].start;
            for (index, place) in matches.iter().enumerate() {
                assert_eq!(shows(&view, *place), (index < 2) == is_table, "{index}");
            }
        }
        view.type_at(0..0, "more ");
        view.check();
        let update = view.note.show_found(None).unwrap();
        view.follow(&update);
        view.check();
        for place in view.note.find("mango").unwrap() {
            assert!(!shows(&view, place));
        }
    }

    #[test]
    fn what_is_folded_is_left_out_until_the_cursor_or_an_edit_is_in_it() {
        let text = "# One\n\ntext\n\n## Two\n\n- a\n  - b\n\n# Three\nend";
        let mut view = View::new(text);
        let at = |text: &str, part: &str| text.find(part).unwrap();
        let hidden = |view: &View, part: &str| {
            let (_, content, _) = view.looks[view.text().find(part).unwrap()].unwrap();
            content == SpanContent::Hidden
        };
        let fold = |view: &mut View, command: &str, offset: usize| {
            let update = view.note.fold(command, NoteRange::from(offset..offset));
            update.inspect(|update| view.follow(update))
        };

        fold(&mut view, "editor.toggle-fold", at(text, "# One")).unwrap();
        assert!(hidden(&view, "text") && hidden(&view, "b") && !hidden(&view, "Three"));
        view.check();

        view.select(Some(5..5));
        view.type_at(5..5, "!");
        assert!(hidden(&view, "text"));
        view.check();
        view.select(Some(at(&view.text(), "b")..at(&view.text(), "b")));
        assert!(!hidden(&view, "text"));
        view.check();

        let item = at(&view.text(), "a\n");
        let update = fold(&mut view, "editor.toggle-fold", item).unwrap();
        let end = at(&view.text(), "- a") + 3;
        assert_eq!(update.cursor, Some(NoteRange::from(end..end)));
        view.check();

        fold(&mut view, "editor.fold-all", 0).unwrap();
        assert!(hidden(&view, "Two") && hidden(&view, "end"));
        view.check();
        let found = view.note.find("b").unwrap()[0];
        let update = view.note.reveal(found.start).unwrap();
        view.follow(&update);
        assert!(!hidden(&view, "b") && hidden(&view, "end"));
        view.check();
        fold(&mut view, "editor.unfold-all", 0).unwrap();
        assert!(!hidden(&view, "end"));
        assert_eq!(fold(&mut view, "editor.unfold-all", 0), None);
        view.check();
    }

    #[test]
    fn markdown_source_shows_every_character() {
        let note =
            OpenNote::new(NOTE, Arc::new(NoteLook::new("{}", None, false, true, "[]"))).unwrap();
        let whole = NoteRange::from(0..NOTE.encode_utf16().count());
        let patch = note.paint(whole);
        let is_text = |span: &NoteSpan| span.content == SpanContent::Text;
        assert!(patch.spans.iter().all(is_text));
    }

    #[test]
    fn a_task_stays_as_it_is_without_the_right_to_change_it() {
        let view = View::new("- [ ] one");
        assert_eq!(view.note.tap(3, false).unwrap(), None);
        assert_eq!(view.text(), view.note.text().text);
    }
}
