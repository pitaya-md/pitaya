//! Vim mode for the editor.
//!
//! [`Vim`] reads the keys of one editor. It renders the line where `:`, `/` and `?` are typed, so
//! its owner puts it below the text.

mod change;
mod command;
mod ex;
mod jumps;
mod line;
mod lines;
mod macros;
mod mappings;
mod movement;
mod places;
mod registers;
mod text;

use editor::{Buffer, BufferEvent, CaretShape, ChangeSet, Editor, Selection, Selections, Snapshot};
use gpui::{App, Context, Entity, Focusable, KeystrokeEvent, Subscription, Window};
use std::{ops::Range, rc::Rc, sync::Arc, time::Instant};

pub use ex::{ExCommand, ExCommands};

use command::{Command, InsertAt, Key, Motion, Stop, Target, Verb, VisualKind, parse};
use line::CommandLine;
use macros::{Recording, SELECTED_ROWS, Step};
use mappings::Mapping;
use places::Places;
use registers::{LastChange, Reach, shared};
use text::Text;

language::translations!();

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Insert,
    /// Typing goes over the text.
    Replace,
    Visual,
    VisualLine,
    VisualBlock,
}

/// The two characters that a selection reaches from and to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ends {
    anchor: usize,
    head: usize,
}

/// Vim mode for one editor. While it exists the editor's keys are commands.
pub struct Vim {
    editor: Entity<Editor>,
    mode: Mode,
    /// What was pressed of a command that is not complete.
    keys: Vec<Key>,
    ends: Ends,
    /// The column that moving up and down keeps.
    column: Option<usize>,
    /// The same for rows on the screen.
    row_goal: Option<Selection>,
    /// What this made the selections, to tell when somebody else changes them.
    own: Option<Selections>,
    inserting: Option<Inserting>,
    is_repeating: bool,
    places: Places,
    line: Option<CommandLine>,
    /// What waits for what is searched for, such as `d/word`.
    waiting: Option<Command>,
    indent: String,
    recording: Option<Recording>,
    /// The macros that run now, each one from the one before it.
    playing: Vec<char>,
    /// Whether a move led nowhere, which ends a macro.
    is_stuck: bool,
    /// How many things press keys now, each one inside the one before it.
    feeding: usize,
    /// When the first of them began.
    fed_since: Option<Instant>,
    /// Whether they took too long, so that all of them end.
    is_cut: bool,
    /// The line after `:`, `/` or `?` while keys that nobody presses type it.
    fed_line: Option<(char, String)>,
    is_in_found: bool,
    /// What was pressed that can still become a mapping.
    held: Vec<Key>,
    typed_at: Option<Instant>,
    /// The mappings that run now. None of them starts again inside itself.
    running: Vec<Rc<Mapping>>,
    /// The names after `:` that run now.
    running_names: Vec<String>,
    /// Whether keys mean what they mean without mappings.
    is_plain: bool,
    _subscriptions: [Subscription; 3],
}

/// Text that is being typed after a command.
struct Inserting {
    before: Snapshot,
    caret: usize,
    count: usize,
    /// What comes before the text each time that the count repeats it.
    opening: String,
    command: Command,
    reach: Option<Reach>,
    /// From when on somebody typed, and not a macro or a mapping.
    by_hand_from: Option<(Snapshot, usize)>,
}

/// What was typed, and how much it replaced around the caret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Inserted {
    before: usize,
    after: usize,
    text: String,
}

type Edits = Vec<(Range<usize>, Arc<str>)>;

impl Vim {
    /// `indent` is what `>` puts before a line.
    pub fn new(
        editor: Entity<Editor>,
        indent: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let this = cx.weak_entity();
        let own_window = window.window_handle();
        let buffer = editor.read(cx).buffer().clone();
        let places = Places::new(buffer.read(cx).snapshot());
        let subscriptions = [
            cx.subscribe(&buffer, |this, _, BufferEvent::Edited(_), cx| {
                this.follow_text(cx);
            }),
            cx.subscribe_in(&editor, window, |this, _, event, _, cx| {
                if *event == editor::EditorEvent::SelectionsChanged {
                    this.follow_selections(cx);
                }
            }),
            cx.intercept_keystrokes(move |event, window, cx| {
                if window.window_handle() == own_window {
                    this.update(cx, |this, cx| this.intercept(event, window, cx))
                        .ok();
                }
            }),
        ];
        let mut vim = Self {
            editor,
            mode: Mode::Normal,
            keys: Vec::new(),
            ends: Ends { anchor: 0, head: 0 },
            column: None,
            row_goal: None,
            own: None,
            inserting: None,
            is_repeating: false,
            places,
            line: None,
            waiting: None,
            indent,
            recording: None,
            playing: Vec::new(),
            is_stuck: false,
            feeding: 0,
            fed_since: None,
            is_cut: false,
            fed_line: None,
            is_in_found: false,
            held: Vec::new(),
            typed_at: None,
            running: Vec::new(),
            running_names: Vec::new(),
            is_plain: false,
            _subscriptions: subscriptions,
        };
        vim.set_mode(Mode::Normal, cx);
        vim.follow_selections(cx);
        vim
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_indent(&mut self, indent: String) {
        self.indent = indent;
    }

    /// Gives the editor its usual keys back. Call it before the last handle is dropped.
    pub fn turn_off(&mut self, cx: &mut Context<Self>) {
        if self.inserting.take().is_some() {
            self.buffer(cx).update(cx, |it, _| it.end_undo_group());
        }
        self.editor.update(cx, |editor, cx| {
            editor.insert_typing();
            editor.set_caret_shape(CaretShape::Bar, cx);
            editor.set_matches(&editor.snapshot().clone(), [], cx);
        });
    }

    fn buffer(&self, cx: &App) -> Entity<Buffer> {
        self.editor.read(cx).buffer().clone()
    }

    fn snapshot(&self, cx: &App) -> Snapshot {
        self.buffer(cx).read(cx).snapshot()
    }

    fn text<'a>(&self, snapshot: &'a Snapshot, cx: &App) -> Text<'a> {
        Text {
            snapshot,
            start: self.editor.read(cx).text_start().min(snapshot.len()),
        }
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.mode = mode;
        let this = cx.weak_entity();
        self.editor.update(cx, |editor, cx| {
            if mode == Mode::Insert {
                editor.insert_typing();
            } else {
                let read = move |text: &str, window: &mut Window, cx: &mut App| {
                    let read = |this: &mut Self, cx: &mut Context<Self>| {
                        for character in text.chars() {
                            this.press(Key::Char(character), window, cx);
                        }
                    };
                    this.update(cx, read).ok();
                };
                editor.read_typing(read, cx);
            }
            let shape = match mode {
                Mode::Insert => CaretShape::Bar,
                _ => CaretShape::Block,
            };
            editor.set_caret_shape(shape, cx);
        });
        cx.notify();
    }

    fn is_visual(&self) -> bool {
        self.visual_kind().is_some()
    }

    fn visual_kind(&self) -> Option<VisualKind> {
        match self.mode {
            Mode::Visual => Some(VisualKind::Chars),
            Mode::VisualLine => Some(VisualKind::Lines),
            Mode::VisualBlock => Some(VisualKind::Block),
            _ => None,
        }
    }

    /// Takes the keys that type no text before anything else gets them.
    fn intercept(&mut self, event: &KeystrokeEvent, window: &mut Window, cx: &mut Context<Self>) {
        let special = Key::special(&event.keystroke);
        let is_typing = self.mode == Mode::Insert && self.line.is_none();
        let Some(key) = special.or_else(|| is_typing.then(|| Key::typed(&event.keystroke))?) else {
            return;
        };
        if let Some(line) = &self.line
            && line.is_focused(window, cx)
        {
            if self.press_in_line(key, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        let editor = self.editor.read(cx);
        if !editor.focus_handle(cx).is_focused(window)
            || editor.is_reading()
            || editor.is_composing()
        {
            return;
        }
        let is_taken = match self.mode {
            Mode::Insert => {
                self.press_mapping_in_text(key, window, cx) || self.press_while_inserting(key, cx)
            }
            Mode::Replace => self.press_while_replacing(key, cx),
            _ => {
                let mut keys = self.keys.clone();
                keys.push(key);
                let is_known =
                    parse(&keys, self.is_visual()) != Err(Stop::Unknown) || self.is_mapped(key, cx);
                let is_first = self.keys.is_empty() && self.held.is_empty();
                if is_known || !is_first || !matches!(key, Key::Ctrl(_)) {
                    self.press(key, window, cx);
                    true
                } else {
                    false
                }
            }
        };
        if is_taken {
            cx.stop_propagation();
        }
    }

    fn press_while_inserting(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        match key {
            Key::Escape => self.stop_inserting(cx),
            Key::Ctrl('w') => self.delete_before_caret(Motion::WordBack { is_big: false }, cx),
            Key::Ctrl('u') => self.delete_before_caret(Motion::LineStart, cx),
            _ => return false,
        }
        true
    }

    fn press_while_replacing(&mut self, key: Key, cx: &mut Context<Self>) -> bool {
        let motion = match key {
            Key::Escape => {
                self.stop_inserting(cx);
                return true;
            }
            Key::Enter => {
                self.type_over("\n", cx);
                return true;
            }
            Key::Tab => {
                self.type_over("\t", cx);
                return true;
            }
            Key::Backspace => Motion::Left,
            _ => return false,
        };
        self.move_carets(cx, |text, at| text.target(motion, at, None));
        true
    }

    /// Takes a key in Normal or a Visual mode.
    fn press(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.editor.read(cx).is_reading() {
            return;
        }
        if self.mode == Mode::Replace {
            if let Key::Char(character) = key {
                self.type_over(&character.to_string(), cx);
            }
            return;
        }
        if self.line.as_ref().is_some_and(CommandLine::is_message) {
            self.close_line(window, cx);
        }
        let is_first = self.keys.is_empty() && self.held.is_empty();
        if self.recording.is_some() && is_first && key == Key::Char('q') {
            return self.stop_recording(cx);
        }
        self.record(Step::Key(key));
        self.press_mapped(key, window, cx);
    }

    /// Takes a key as what it means without mappings.
    fn press_own(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if key == Key::Escape && !self.keys.is_empty() {
            self.keys.clear();
            return;
        }
        self.keys.push(key);
        match parse(&self.keys, self.is_visual()) {
            Ok(command) => {
                self.keys.clear();
                self.run(command, window, cx);
            }
            Err(Stop::Unknown) => self.keys.clear(),
            Err(Stop::Incomplete) => {}
        }
    }

    fn run(&mut self, command: Command, window: &mut Window, cx: &mut Context<Self>) {
        if let Verb::Move(Motion::Search { is_forward })
        | Verb::Operate(_, Target::Motion(Motion::Search { is_forward })) = command.verb
        {
            self.waiting = Some(command);
            self.ask(if is_forward { '/' } else { '?' }, "", window, cx);
            return;
        }
        let keeps_column = matches!(
            command.verb,
            Verb::Move(Motion::Up | Motion::Down | Motion::LineEnd)
        );
        if !keeps_column {
            self.column = None;
        }
        if command.is_change() && !self.editor.read(cx).accepts_typing() {
            return;
        }
        if self.mode == Mode::Normal {
            // A click can put the caret behind the last character of a line.
            let snapshot = self.snapshot(cx);
            let text = self.text(&snapshot, cx);
            let carets = self.carets(cx);
            if carets
                .iter()
                .any(|caret| text.on_character(*caret) != *caret)
            {
                self.select_carets(carets, cx);
            }
        }
        let reach = self.reach(cx);
        if command.is_change() && !self.is_repeating {
            shared(cx).change = Some(LastChange {
                command,
                reach,
                inserted: None,
            });
        }
        let count = command.count();
        match command.verb {
            Verb::Move(motion) => self.go(motion, command.count, window, cx),
            Verb::Operate(operator, target) => {
                self.operate(operator, target, &command, reach, window, cx);
            }
            Verb::Insert(at) => self.insert(at, command, reach, cx),
            Verb::Overwrite => {
                self.start_inserting(command, count, String::new(), None, cx);
                self.set_mode(Mode::Replace, cx);
            }
            Verb::SelectObject(object) => self.select_object(object, count, cx),
            Verb::Replace(character) => self.replace_characters(character, count, cx),
            Verb::ToggleCase => self.toggle_case(count, cx),
            Verb::Join { has_space } => self.join(count, has_space, cx),
            Verb::Add { is_negative } => self.add(count, is_negative, cx),
            Verb::Paste { is_after } => self.paste(is_after, &command, cx),
            Verb::Undo | Verb::Redo => {
                let is_undo = command.verb == Verb::Undo;
                self.travel(count, is_undo, cx);
            }
            Verb::Repeat => self.repeat(command.count, window, cx),
            Verb::Visual(kind) => self.toggle_visual(kind, cx),
            Verb::LastVisual => self.select_last(cx),
            Verb::SwapEnds => {
                let Ends { anchor, head } = self.ends;
                self.ends = Ends {
                    anchor: head,
                    head: anchor,
                };
                self.show_visual(cx);
            }
            Verb::SetMark(name) => {
                let head = self.head(cx);
                self.follow_text(cx);
                self.places.marks.insert(name, head);
            }
            Verb::Scroll(scroll) => self.scroll(scroll, command.count, window, cx),
            Verb::CommandLine => {
                let start = if self.is_visual() { SELECTED_ROWS } else { "" };
                self.leave_visual(cx);
                self.ask(':', start, window, cx);
            }
            Verb::Leave if self.is_visual() => {
                let head = self.ends.head;
                self.leave_visual(cx);
                self.select(Selection::caret(head), cx);
            }
            Verb::Leave => {
                let primary = self.editor.read(cx).selections().primary();
                self.select(primary, cx);
            }
            Verb::Record(register) => self.start_recording(register, cx),
            Verb::Play(register) => self.play(register, count, window, cx),
            Verb::WalkJumps { is_back } => self.walk_jumps(count, is_back, cx),
        }
    }

    /// Opens the line where people type, or one that only takes the keys that nobody presses.
    fn ask(&mut self, prompt: char, start: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.feeding > 0 {
            self.fed_line = Some((prompt, start.to_owned()));
        } else {
            self.open_line(prompt, start, window, cx);
        }
    }

    /// Does the last change again, with another count when there is one.
    fn repeat(&mut self, count: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut change) = shared(cx).change.clone() else {
            return;
        };
        if count.is_some() {
            change.command.count = count;
            if let Some(change) = &mut shared(cx).change {
                change.command.count = count;
            }
        }
        self.is_repeating = true;
        self.buffer(cx).update(cx, |it, _| it.start_undo_group());
        if let Some(reach) = change.reach {
            self.reach_again(reach, cx);
        }
        self.run(change.command, window, cx);
        if self.inserting.is_some() {
            if let Some(inserted) = &change.inserted {
                self.insert_again(inserted, cx);
            }
            self.stop_inserting(cx);
        }
        self.buffer(cx).update(cx, |it, _| it.end_undo_group());
        self.is_repeating = false;
    }

    /// Sets the selections. In Normal mode a caret is on a character.
    fn select(&mut self, selections: impl Into<Selections>, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let mut selections = selections.into();
        if self.mode == Mode::Normal {
            let text = self.text(&snapshot, cx);
            selections = selections
                .transform(|it| Selection::caret(text.on_character(it.head.min(text.end()))));
        }
        self.editor
            .update(cx, |editor, cx| editor.set_selections(selections, cx));
        self.own = Some(self.editor.read(cx).selections().clone());
    }

    /// Takes over what the mouse, another command or another editor selected.
    fn follow_selections(&mut self, cx: &mut Context<Self>) {
        let selections = self.editor.read(cx).selections().clone();
        if self.own.as_ref() == Some(&selections)
            || matches!(self.mode, Mode::Insert | Mode::Replace)
        {
            return;
        }
        self.own = Some(selections.clone());
        self.keys.clear();
        self.held.clear();
        self.column = None;
        let primary = selections.primary();
        if primary.is_caret() {
            if self.is_visual() {
                self.set_mode(Mode::Normal, cx);
            }
            return;
        }
        let snapshot = self.snapshot(cx);
        let last = |offset| snapshot.previous_grapheme(offset);
        self.ends = if primary.is_reversed() {
            Ends {
                anchor: last(primary.anchor),
                head: primary.head,
            }
        } else {
            Ends {
                anchor: primary.anchor,
                head: last(primary.head),
            }
        };
        if self.mode != Mode::Visual {
            self.set_mode(Mode::Visual, cx);
        }
    }

    /// The character that the primary caret is on.
    fn head(&self, cx: &App) -> usize {
        if self.is_visual() {
            self.ends.head
        } else {
            self.editor.read(cx).selections().primary().head
        }
    }

    fn carets(&self, cx: &App) -> Vec<usize> {
        let selections = self.editor.read(cx).selections();
        selections.iter().map(|selection| selection.head).collect()
    }

    /// Changes the text and puts the carets where `after` says, in offsets of the new text.
    fn edit(
        &mut self,
        edits: Edits,
        after: impl FnOnce(&ChangeSet, &Text) -> Vec<usize>,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.snapshot(cx);
        let changes = ChangeSet::new(&snapshot, edits).and_then(|changes| {
            self.editor
                .update(cx, |editor, cx| editor.fit_changes(&changes, cx))
        });
        let changes = match changes {
            Ok(changes) => changes,
            Err(error) => return log::error!("cannot change the text: {error}"),
        };
        let rough = self.editor.read(cx).selections().primary().head;
        let rough = Selection::caret(changes.map_offset(rough, editor::Bias::Left));
        let applied = self
            .editor
            .update(cx, |editor, cx| editor.apply(changes.clone(), rough, cx));
        if let Err(error) = applied {
            return log::error!("cannot change the text: {error}");
        }
        let snapshot = self.snapshot(cx);
        let carets = after(&changes, &self.text(&snapshot, cx));
        self.select_carets(carets, cx);
    }

    fn select_carets(&mut self, carets: Vec<usize>, cx: &mut Context<Self>) {
        let mut carets = carets.into_iter().map(Selection::caret);
        if let Some(first) = carets.next() {
            self.select(Selections::new(first, carets), cx);
        }
    }

    /// The rows of a block are one place again when its command ends.
    fn keep_first_caret(&mut self, cx: &mut Context<Self>) {
        let first = self.carets(cx)[0];
        self.select(Selection::caret(first), cx);
    }

    fn move_carets(
        &mut self,
        cx: &mut Context<Self>,
        target: impl Fn(&Text, usize) -> Option<usize>,
    ) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let selections = self.editor.read(cx).selections().transform(|selection| {
            Selection::caret(target(&text, selection.head).unwrap_or(selection.head))
        });
        self.select(selections, cx);
    }

    /// Where a mark is now.
    fn marked(&self, name: char) -> Option<usize> {
        match name {
            '\'' | '`' => self.places.jumps.previous,
            '<' | '>' => {
                let (_, Ends { anchor, head }) = self.places.last_visual?;
                Some(if name == '<' {
                    anchor.min(head)
                } else {
                    anchor.max(head)
                })
            }
            _ => self.places.marks.get(&name).copied(),
        }
    }

    fn insert(
        &mut self,
        at: InsertAt,
        command: Command,
        reach: Option<Reach>,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let count = command.count();
        if let Some(kind) = self.visual_kind() {
            let carets = self.visual_carets(kind, at, &text);
            self.leave_visual(cx);
            self.start_inserting(command, count, String::new(), reach, cx);
            self.select_carets(carets, cx);
            return self.mark_insertion(cx);
        }
        let carets = self.carets(cx);
        let place = |caret: usize| {
            let row = text.row(caret);
            match at {
                InsertAt::Caret => caret,
                InsertAt::AfterCaret => text.after(caret),
                InsertAt::FirstNonblank => text.line(row).start + text.indent(row).len(),
                InsertAt::LineEnd => text.line(row).end,
                InsertAt::NewLineBelow => {
                    let last = self.editor.read(cx).rows_drawn_with(row).end - 1;
                    text.line(last).end
                }
                InsertAt::NewLineAbove => text.line(row).start,
            }
        };
        let places: Vec<_> = carets.iter().map(|caret| place(*caret)).collect();
        if !matches!(at, InsertAt::NewLineBelow | InsertAt::NewLineAbove) {
            self.start_inserting(command, count, String::new(), reach, cx);
            self.select_carets(places, cx);
            return self.mark_insertion(cx);
        }
        let indent = text.indent(text.row(carets[0]));
        let is_below = at == InsertAt::NewLineBelow;
        let line_break = self.buffer(cx).read(cx).line_ending().as_str();
        let (line, caret_in_line) = if is_below {
            let line = format!("{line_break}{indent}");
            let length = line.len();
            (line, length)
        } else {
            (format!("{indent}{line_break}"), indent.len())
        };
        let opening = format!("{line_break}{indent}");
        self.start_inserting(command, count, opening, reach, cx);
        let edits = places.iter().map(|at| (*at..*at, line.as_str().into()));
        self.edit(
            edits.collect(),
            |changes, _| {
                let starts = changes.new_ranges().map(|range| range.start);
                starts.map(|start| start + caret_in_line).collect()
            },
            cx,
        );
        self.mark_insertion(cx);
    }

    /// Starts typing. Everything until [`stop_inserting`](Self::stop_inserting) is one undo step.
    fn start_inserting(
        &mut self,
        command: Command,
        count: usize,
        opening: String,
        reach: Option<Reach>,
        cx: &mut Context<Self>,
    ) {
        self.buffer(cx).update(cx, |it, _| it.start_undo_group());
        self.set_mode(Mode::Insert, cx);
        self.inserting = Some(Inserting {
            before: self.snapshot(cx),
            caret: 0,
            count,
            opening,
            command,
            reach,
            by_hand_from: None,
        });
        self.mark_insertion(cx);
    }

    /// Remembers the text and the caret from which typing starts.
    fn mark_insertion(&mut self, cx: &mut Context<Self>) {
        let before = self.snapshot(cx);
        let caret = self.carets(cx)[0];
        let is_by_hand = self.feeding == 0;
        if let Some(inserting) = &mut self.inserting {
            inserting.by_hand_from = is_by_hand.then(|| (before.clone(), caret));
            (inserting.before, inserting.caret) = (before, caret);
        }
    }

    /// Goes back to Normal mode, repeats what was typed as the count says, and keeps it for `.`.
    fn stop_inserting(&mut self, cx: &mut Context<Self>) {
        let Some(inserting) = self.inserting.take() else {
            return self.set_mode(Mode::Normal, cx);
        };
        let is_replacing = self.mode == Mode::Replace;
        let is_block = matches!(inserting.reach, Some(reach) if reach.kind == VisualKind::Block);
        if self.recording.is_some()
            && let Some((before, caret)) = &inserting.by_hand_from
        {
            self.record(Step::Typed(self.inserted(before, *caret, cx)));
        }
        let inserted = self.inserted(&inserting.before, inserting.caret, cx);
        let typed = &inserted.text;
        let is_only_typed = inserted.before == 0 && (inserted.after == 0 || is_replacing);
        if inserting.count > 1 && is_only_typed && !typed.is_empty() {
            let more = format!("{}{typed}", inserting.opening).repeat(inserting.count - 1);
            self.insert_text(&more, cx);
        }
        if !self.is_repeating {
            shared(cx).change = Some(LastChange {
                command: inserting.command,
                reach: inserting.reach,
                inserted: Some(inserted),
            });
        }
        self.buffer(cx).update(cx, |it, _| it.end_undo_group());
        self.set_mode(Mode::Normal, cx);
        if is_block {
            self.keep_first_caret(cx);
        }
        self.move_carets(cx, |text, at| {
            Some(text.previous(at).max(text.line_around(at).start))
        });
    }

    /// What typing changed around the caret since it started.
    fn inserted(&self, before: &Snapshot, caret: usize, cx: &App) -> Inserted {
        let changes = self.buffer(cx).read(cx).changes_since(before);
        let after = self.snapshot(cx);
        let edits = changes.edits();
        // Of several carets, the first one says what was typed.
        let line = before.line_range(before.row_at(caret.min(before.len())));
        let is_alone = self.editor.read(cx).selections().len() == 1;
        let own = edits.iter().filter(|edit| {
            is_alone || line.start <= edit.range.start && edit.range.end <= line.end
        });
        let range = own.fold(None::<Range<usize>>, |hull, edit| {
            Some(match hull {
                Some(hull) => hull.start.min(edit.range.start)..hull.end.max(edit.range.end),
                None => edit.range.clone(),
            })
        });
        let range = range.unwrap_or(caret..caret);
        let range = range.start.min(caret)..range.end.max(caret);
        let start = changes.map_offset(range.start, editor::Bias::Left);
        let end = changes
            .map_offset(range.end, editor::Bias::Right)
            .max(start);
        Inserted {
            before: caret - range.start,
            after: range.end - caret,
            text: after.slice(start..end).into_owned(),
        }
    }

    fn insert_again(&mut self, inserted: &Inserted, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let mut free_from = 0;
        let edits = self.carets(cx).into_iter().map(|caret| {
            let start = text
                .clip(caret.saturating_sub(inserted.before))
                .max(free_from);
            let end = text
                .clip((caret + inserted.after).min(text.end()))
                .max(start);
            free_from = end;
            (start..end, inserted.text.as_str().into())
        });
        self.edit(edits.collect(), ends_of_edits, cx);
    }

    /// Puts text at every caret, and the carets after it.
    fn insert_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let carets = self.carets(cx).into_iter();
        let edits = carets.map(|caret| (caret..caret, text.into())).collect();
        self.edit(edits, ends_of_edits, cx);
    }

    /// Puts a character in the place of the one after each caret.
    fn type_over(&mut self, typed: &str, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let line_break = self.buffer(cx).read(cx).line_ending();
        let typed: Arc<str> = line_break.normalize(typed).into();
        let edits = self
            .carets(cx)
            .into_iter()
            .map(|caret| (caret..text.after(caret), typed.clone()))
            .collect();
        self.edit(edits, ends_of_edits, cx);
    }

    fn delete_before_caret(&mut self, motion: Motion, cx: &mut Context<Self>) {
        let snapshot = self.snapshot(cx);
        let text = self.text(&snapshot, cx);
        let mut free_from = 0;
        let edits = self.carets(cx).into_iter().filter_map(|caret| {
            let start = text.target(motion, caret, None)?.max(free_from).min(caret);
            free_from = caret;
            (start < caret).then(|| (start..caret, "".into()))
        });
        self.edit(edits.collect(), ends_of_edits, cx);
    }

    fn travel(&mut self, count: usize, is_undo: bool, cx: &mut Context<Self>) {
        self.leave_visual(cx);
        self.editor.update(cx, |editor, cx| {
            for _ in 0..count {
                if is_undo {
                    editor.undo(cx);
                } else {
                    editor.redo(cx);
                }
            }
        });
        let starts = self.editor.read(cx).selections().iter();
        let starts = starts.map(|selection| selection.range().start).collect();
        self.select_carets(starts, cx);
    }
}

fn ends_of_edits(changes: &ChangeSet, _: &Text) -> Vec<usize> {
    changes.new_ranges().map(|range| range.end).collect()
}
