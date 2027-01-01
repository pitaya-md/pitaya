//! Time from a keystroke to a complete frame, at the middle of a 1 MB note with Live Preview.
//!
//! `cargo bench -p markdown_ui --bench keystroke [-- RUNS]`
//!
//! Each sample covers key dispatch, the edit, parsing and decorating what changed, the layout of
//! the visible lines with the platform's text shaping, and painting into a scene. It leaves out
//! what happens before GPUI gets the key and after the scene is handed to the GPU.
//!
//! The columns under "cpu" count only the time the main thread was running, so they leave out the
//! wait for a free core. The headless scheduler runs background work on that thread and counts
//! steps instead of time, so both columns include decorating in full, where the app would hand a
//! slow update to another thread after a few milliseconds. "late" counts the frames that were
//! drawn before the decorations of the last key were ready.
//!
//! The rows with "in code" type into a code block of the journal. The rows with "enter" time only
//! the enter key, which starts a new item where the caret is in a list. Each one is undone before
//! the next.

use cpu_time::ThreadTime;
use css::ColorScheme;
use editor::{Bias, Buffer, Editor, Selection, bind_default_keys};
use gpui::{
    App, AppContext, Entity, Focusable, HeadlessAppContext, Keystroke, WindowHandle, px, size,
};
use markdown_ui::{LivePreview, MarkdownStyle};
use std::{
    error::Error,
    fmt::{self, Write},
    sync::Arc,
    time::{Duration, Instant},
};
use theme::Theme;

const NOTE_LEN: usize = 1_000_000;
const WARM_UP: usize = 100;
const KEYSTROKES: usize = 1_000;
const ENTERS: usize = 100;
const TYPED: &str = "the *quick* brown **fox**, jumps over the lazy dog. ";

/// Prose, lists, tasks, tables, code and callouts in the proportions of a long journal.
fn journal() -> String {
    let mut note = String::new();
    let mut day = 0;
    while note.len() < NOTE_LEN {
        day += 1;
        write!(
            note,
            "## Day {day}\n\n\
             Met [[People/Ana|Ana]] about the **launch plan** and the *open questions* from \
             [the review](https://example.com/{day}). See `cargo bench` and #work/launch.\n\
             The second line keeps going with ==a highlight==, some $x^2 + y^2$ math and a \
             plain sentence that has no markup at all, because most sentences have none.\n\n\
             - [ ] Send notes to Ana #followup\n\
             - [x] Book the room\n    - nested item with [[Room {day}]]\n\n\
             > [!note]- Details\n> A callout with **bold** text\n> and a second line ^d{day}\n\n\
             | Name | Value |\n| --- | ---: |\n| alpha | {day} |\n| beta | [[B|b]] |\n\n\
             ```rust\nfn day() -> u32 {{\n    {day}\n}}\n```\n\n"
        )
        .expect("writing to a string");
    }
    note
}

/// One list that covers the whole note, the worst case for an edit.
fn single_list() -> String {
    "- [ ] A task with **bold** text, a [[Link]] and a #tag\n".repeat(NOTE_LEN / 55)
}

fn main() -> Result<(), Box<dyn Error>> {
    let runs = std::env::args()
        .skip(1)
        .find_map(|argument| argument.parse().ok())
        .unwrap_or(3);
    println!("{KEYSTROKES} keystrokes per run, times in ms");
    println!(
        "{:12} {:>4} {:^27} {:^27} {:>5}",
        "", "", "elapsed p50 p99 max", "cpu p50 p99 max", "late"
    );
    let text_system = gpui_platform::current_platform(true).text_system();
    for (name, note, near) in [
        ("journal", journal(), "sentence"),
        ("in code", journal(), "fn day"),
        ("one list", single_list(), "text"),
    ] {
        for run in 1..=runs {
            let mut cx = HeadlessAppContext::new(text_system.clone());
            cx.allow_parking();
            let started = Instant::now();
            let session = Session::open(&note, near, &mut cx)?;
            let opened = started.elapsed();
            let samples = session.measure(&mut cx)?;
            println!("{name:12} {run:>4} {samples}   opened in {opened:.0?}");
            let enters = session.measure_enter(&mut cx)?;
            println!("{:12} {run:>4} {enters}", "  enter");
        }
    }
    Ok(())
}

struct Session {
    window: WindowHandle<Editor>,
    editor: Entity<Editor>,
    preview: Entity<LivePreview>,
}

#[derive(Default)]
struct Samples {
    elapsed: Vec<Duration>,
    cpu: Vec<Duration>,
    late: usize,
}

struct Sample {
    elapsed: Duration,
    cpu: Duration,
    is_late: bool,
}

impl Samples {
    fn add(&mut self, sample: Sample) {
        self.elapsed.push(sample.elapsed);
        self.cpu.push(sample.cpu);
        self.late += usize::from(sample.is_late);
    }
}

impl fmt::Display for Samples {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (elapsed, cpu) = (quantiles(&self.elapsed), quantiles(&self.cpu));
        write!(f, "{elapsed} {cpu} {:>5}", self.late)
    }
}

impl Session {
    fn open(note: &str, near: &str, cx: &mut HeadlessAppContext) -> Result<Self, Box<dyn Error>> {
        let middle = note.len() / 2;
        let caret = middle + note[middle..].find(near).ok_or("nowhere to type")?;
        let style = cx.update(|cx| {
            bind_default_keys(cx);
            markdown_ui::bind_default_keys(cx);
            Arc::new(MarkdownStyle::new(Theme::builtin(ColorScheme::Light), cx))
        });
        let window = cx.open_window(size(px(1200.), px(900.)), |window, cx| {
            let buffer = cx.new(|_| Buffer::new(note));
            cx.new(|cx| Editor::new(buffer, style.editor_style().clone(), window, cx))
        })?;
        let (editor, preview) = cx.update(|cx| {
            window
                .update(cx, |editor, window, cx| {
                    window.focus(&editor.focus_handle(cx), cx);
                    window.activate_window();
                    editor.set_selections(Selection::caret(caret), cx);
                    cx.entity()
                })
                .map(|editor| {
                    let shown = editor.clone();
                    let preview = cx.new(|cx| LivePreview::new(shown, style, |_| None, cx));
                    (editor, preview)
                })
        })?;
        while cx.update(|cx| preview.read(cx).document().is_none()) {
            cx.run_until_parked();
        }
        Ok(Self {
            window,
            editor,
            preview,
        })
    }

    fn measure(&self, cx: &mut HeadlessAppContext) -> Result<Samples, Box<dyn Error>> {
        let mut samples = Samples::default();
        let typed = TYPED.chars().map(String::from).collect::<Vec<_>>();
        let deleted = std::iter::repeat_n("backspace", typed.len());
        let keys = typed
            .iter()
            .map(String::as_str)
            .chain(deleted)
            .map(|key| {
                let key = if key == " " { "space" } else { key };
                Keystroke::parse_with_os(key, gpui::OperatingSystem::Mac)
            })
            .collect::<Result<Vec<_>, _>>()?;
        for (index, key) in keys.iter().cycle().take(WARM_UP + KEYSTROKES).enumerate() {
            let before = cx.update(|cx| self.len(cx));
            let sample = self.press(key.clone(), cx)?;
            if cx.update(|cx| self.len(cx)).abs_diff(before) != 1 || !self.shows_caret(cx) {
                return Err(format!("keystroke {index} was not drawn").into());
            }
            if index >= WARM_UP {
                samples.add(sample);
            }
            cx.advance_clock(Duration::from_millis(90));
        }
        Ok(samples)
    }

    fn measure_enter(&self, cx: &mut HeadlessAppContext) -> Result<Samples, Box<dyn Error>> {
        let mut samples = Samples::default();
        let enter = Keystroke::parse("enter")?;
        let os = cx.update(|cx| cx.platform_info().os);
        let undo = Keystroke::parse_with_os("secondary-z", os)?;
        for _ in 0..ENTERS {
            let before = cx.update(|cx| self.len(cx));
            let sample = self.press(enter.clone(), cx)?;
            if cx.update(|cx| self.len(cx)) <= before || !self.shows_caret(cx) {
                return Err("a new line was not drawn".into());
            }
            samples.add(sample);
            self.press(undo.clone(), cx)?;
            if cx.update(|cx| self.len(cx)) != before {
                return Err("a new line was not undone".into());
            }
        }
        Ok(samples)
    }

    /// Presses a key and waits until the note is decorated.
    fn press(&self, key: Keystroke, cx: &mut HeadlessAppContext) -> Result<Sample, Box<dyn Error>> {
        let start = Instant::now();
        let cpu_start = ThreadTime::now();
        cx.update_window(self.window.into(), |_, window, cx| {
            window.dispatch_keystroke(key, cx);
        })?;
        let sample = Sample {
            cpu: cpu_start.elapsed(),
            elapsed: start.elapsed(),
            is_late: cx.update(|cx| self.preview.read(cx).document().is_none()),
        };
        while cx.update(|cx| self.preview.read(cx).document().is_none()) {
            cx.run_until_parked();
        }
        Ok(sample)
    }

    fn len(&self, cx: &App) -> usize {
        self.editor.read(cx).snapshot().len()
    }

    fn shows_caret(&self, cx: &mut HeadlessAppContext) -> bool {
        cx.update(|cx| {
            let editor = self.editor.read(cx);
            let caret = editor.selections().primary().head;
            editor.caret_bounds(caret, Bias::Left).is_some()
        })
    }
}

fn quantiles(samples: &[Duration]) -> String {
    let mut samples = samples.to_vec();
    samples.sort_unstable();
    let at = |quantile: f64| {
        let index = ((samples.len() - 1) as f64 * quantile).round() as usize;
        samples[index].as_secs_f64() * 1000.
    };
    format!("{:>8.2} {:>8.2} {:>9.2}", at(0.5), at(0.99), at(1.))
}
