//! Keys that nobody presses: those of macros, mappings and `:normal`.

use gpui::{Context, Window};
use language::tr;
use std::time::Duration;

use crate::{
    Inserted, Mode, Vim,
    command::{Key, Motion, VisualKind},
    mappings::{parse_keys, write_key},
    registers::{self, Register, shared},
};

/// One part of a macro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Key(Key),
    /// What was typed into the text until Escape.
    Typed(Inserted),
    /// What was typed after `:`, `/` or `?`.
    Line(String),
}

/// The macro of a register. The register also has it as text, which people can edit. Then the text
/// is what runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct Macro {
    text: String,
    steps: Vec<Step>,
}

pub(crate) struct Recording {
    pub register: char,
    pub steps: Vec<Step>,
}

/// How long keys that nobody presses can hold up the app.
const MAX_TIME: Duration = Duration::from_secs(5);

/// What `:` starts with while text is selected.
pub(crate) const SELECTED_ROWS: &str = "'<,'>";

fn write_steps(steps: &[Step]) -> String {
    let write = |text: &str| -> String {
        let keys = text.chars().map(|character| match character {
            '\n' => Key::Enter,
            character => Key::Char(character),
        });
        keys.map(write_key).collect()
    };
    let written = steps.iter().map(|step| match step {
        Step::Key(key) => write_key(*key),
        Step::Typed(inserted) => format!("{}<Esc>", write(&inserted.text)),
        Step::Line(line) => {
            let typed = line.strip_prefix(SELECTED_ROWS).unwrap_or(line);
            format!("{}<CR>", write(typed))
        }
    });
    written.collect()
}

impl Vim {
    pub(crate) fn record(&mut self, step: Step) {
        if let Some(recording) = &mut self.recording {
            recording.steps.push(step);
        }
    }

    pub(crate) fn start_recording(&mut self, register: char, cx: &mut Context<Self>) {
        self.recording = Some(Recording {
            register,
            steps: Vec::new(),
        });
        cx.notify();
    }

    pub(crate) fn stop_recording(&mut self, cx: &mut Context<Self>) {
        let Some(Recording {
            register,
            mut steps,
        }) = self.recording.take()
        else {
            return;
        };
        cx.notify();
        let shared = shared(cx);
        let name = register.to_ascii_lowercase();
        if register.is_ascii_uppercase()
            && let Some(before) = shared.macros.remove(&name)
        {
            steps.splice(0..0, before.steps);
        }
        let text = write_steps(&steps);
        shared.set_register(
            name,
            Register {
                text: text.clone(),
                kind: Some(VisualKind::Chars),
            },
        );
        shared.macros.insert(name, Macro { text, steps });
    }

    /// Runs the macro of a register. `@` is the last one that ran, and `:` the last typed line.
    pub(crate) fn play(
        &mut self,
        name: char,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = match name {
            '@' => shared(cx).last_macro,
            name => Some(name.to_ascii_lowercase()),
        };
        let Some(name) = name else {
            return self.show_message(tr!("There is no last macro"), cx);
        };
        if self.playing.contains(&name) {
            return self.show_message(tr!("The macro @{name} runs itself"), cx);
        }
        shared(cx).last_macro = Some(name);
        let steps = if name == ':' {
            let line = shared(cx).last_line.clone();
            line.map(|line| vec![Step::Key(Key::Char(':')), Step::Line(line)])
        } else {
            registers::read(Some(name), cx).map(|register| {
                let recorded = shared(cx).macros.get(&name);
                match recorded.filter(|it| it.text == register.text) {
                    Some(recorded) => recorded.steps.clone(),
                    None => {
                        let mut keys = parse_keys(&register.text);
                        if register.kind == Some(VisualKind::Lines) {
                            keys.push(Key::Enter);
                        }
                        keys.into_iter().map(Step::Key).collect()
                    }
                }
            })
        };
        let Some(steps) = steps.filter(|steps| !steps.is_empty()) else {
            return self.show_message(tr!("Nothing is in the register {name}"), cx);
        };
        self.playing.push(name);
        let is_plain = std::mem::take(&mut self.is_plain);
        self.start_feeding(cx);
        self.is_stuck = false;
        'runs: for _ in 0..count {
            let before = self.state(cx);
            for step in &steps {
                if !self.goes_on(cx) {
                    break 'runs;
                }
                match step {
                    Step::Key(key) => self.press_fed(*key, window, cx),
                    Step::Typed(inserted) if self.inserting.is_some() => {
                        self.insert_again(inserted, cx);
                        self.stop_inserting(cx);
                    }
                    Step::Typed(_) => {}
                    Step::Line(line) => {
                        if let Some((prompt, _)) = self.fed_line.take() {
                            self.submit(prompt, line, window, cx);
                        }
                    }
                }
                if self.is_stuck {
                    break 'runs;
                }
            }
            if self.state(cx) == before {
                break;
            }
        }
        self.end_feeding(window, cx);
        self.is_plain = is_plain;
        self.playing.pop();
    }

    /// Presses keys as if somebody did.
    pub(crate) fn feed(&mut self, keys: &[Key], window: &mut Window, cx: &mut Context<Self>) {
        self.start_feeding(cx);
        self.press_all(keys, window, cx);
        self.end_feeding(window, cx);
    }

    fn press_all(&mut self, keys: &[Key], window: &mut Window, cx: &mut Context<Self>) {
        for key in keys {
            if !self.goes_on(cx) {
                return;
            }
            self.press_fed(*key, window, cx);
        }
    }

    /// Runs keys from Normal mode and back to it, for `:normal`.
    pub(crate) fn feed_whole(
        &mut self,
        keys: &[Key],
        is_plain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let is_plain = std::mem::replace(&mut self.is_plain, is_plain);
        self.start_feeding(cx);
        self.press_all(keys, window, cx);
        self.go_back_to_normal(window, cx);
        self.end_feeding(window, cx);
        self.is_plain = is_plain;
    }

    fn go_back_to_normal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.fed_line = None;
        self.waiting = None;
        self.keys.clear();
        self.held.clear();
        if self.inserting.is_some() {
            self.stop_inserting(cx);
        }
        if self.is_visual() {
            self.press_own(Key::Escape, window, cx);
        }
    }

    /// Whether there is time for more. It also keeps up with the text.
    pub(crate) fn goes_on(&mut self, cx: &mut Context<Self>) -> bool {
        self.follow_text(cx);
        let now = cx.background_executor().now();
        self.is_cut |= self
            .fed_since
            .is_some_and(|since| now.duration_since(since) > MAX_TIME);
        !self.is_cut
    }

    /// All that a run of a macro can change. When it is the same after a run, so it is after more.
    fn state(&self, cx: &mut Context<Self>) -> impl PartialEq + use<> {
        let editor = self.editor.read(cx);
        (
            (editor.snapshot().version(), editor.selections().clone()),
            (editor.scroll_top(), self.mode, self.ends),
            (self.keys.clone(), self.held.clone(), self.fed_line.clone()),
            shared(cx).effects,
        )
    }

    /// Everything until [`end_feeding`](Self::end_feeding) undoes as one step.
    pub(crate) fn start_feeding(&mut self, cx: &mut Context<Self>) {
        if self.feeding == 0 {
            self.fed_since = Some(cx.background_executor().now());
            self.is_cut = false;
        }
        self.feeding += 1;
        self.buffer(cx).update(cx, |it, _| it.start_undo_group());
    }

    /// What the keys left open goes on by hand.
    pub(crate) fn end_feeding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.feeding == 1 && self.is_cut {
            self.go_back_to_normal(window, cx);
            self.show_message(
                tr!("That took too long and was stopped. Undo takes it back"),
                cx,
            );
        }
        self.buffer(cx).update(cx, |it, _| it.end_undo_group());
        self.feeding -= 1;
        if self.feeding > 0 {
            return;
        }
        if let Some((prompt, line)) = self.fed_line.take() {
            self.open_line(prompt, &line, window, cx);
        }
        let start = (self.snapshot(cx), self.carets(cx)[0]);
        if let Some(inserting) = &mut self.inserting {
            inserting.by_hand_from = Some(start);
        }
    }

    fn press_fed(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((prompt, mut line)) = self.fed_line.take() {
            match key {
                Key::Enter => return self.submit(prompt, &line, window, cx),
                Key::Escape => {
                    self.waiting = None;
                    return;
                }
                Key::Backspace if line.pop().is_none() => {
                    self.waiting = None;
                    return;
                }
                Key::Char(character) => line.push(character),
                Key::Ctrl('u') => line.clear(),
                _ => {}
            }
            self.fed_line = Some((prompt, line));
            return;
        }
        match self.mode {
            Mode::Insert => self.press_into_text(key, window, cx),
            Mode::Replace => {
                if !self.press_while_replacing(key, cx)
                    && let Key::Char(character) = key
                {
                    self.type_over(&character.to_string(), cx);
                }
            }
            _ => self.press_mapped(key, window, cx),
        }
    }

    fn press_into_text(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        if self.press_while_inserting(key, cx) {
            return;
        }
        match key {
            Key::Char(character) => self.insert_text(&character.to_string(), cx),
            Key::Enter => {
                let line_break = self.buffer(cx).read(cx).line_ending().as_str();
                self.insert_text(line_break, cx);
            }
            Key::Tab => self.insert_text("\t", cx),
            Key::Backspace => self.delete_before_caret(Motion::Back, cx),
            Key::Delete => {
                self.move_carets(cx, |text, at| Some(text.next(at)));
                self.delete_before_caret(Motion::Back, cx);
            }
            Key::Left => self.move_carets(cx, |text, at| {
                Some(text.previous(at).max(text.line_around(at).start))
            }),
            Key::Right => self.move_carets(cx, |text, at| Some(text.after(at))),
            Key::Home => self.move_carets(cx, |text, at| Some(text.line_around(at).start)),
            Key::End => self.move_carets(cx, |text, at| Some(text.line_around(at).end)),
            Key::Up | Key::Down => {
                let motion = if key == Key::Up {
                    Motion::Up
                } else {
                    Motion::Down
                };
                self.go(motion, None, window, cx);
            }
            _ => {}
        }
    }
}
