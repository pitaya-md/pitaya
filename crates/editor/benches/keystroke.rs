//! Time from a keystroke to a complete frame, at the middle of a 1 MB file with 5,000 decorations.
//!
//! `cargo bench -p editor --bench keystroke [-- RUNS]`
//!
//! Each sample covers key dispatch, the edit, moving selections, decorations and heights, the
//! layout of every visible line with the platform's text shaping, and painting into a scene. It
//! leaves out what happens before GPUI gets the key and after the scene is handed to the GPU. A
//! sentence is typed and deleted again and again, so the decorated text stays on the screen.
//!
//! The columns under "cpu" count only the time the main thread was running. On a busy machine the
//! difference between them and the columns under "elapsed" is time spent waiting for a core.

use cpu_time::ThreadTime;
use editor::{
    Bias, Buffer, Decoration, DecorationError, DecorationSet, Editor, EditorStyle, LayerId,
    LineStyle, MarkStyle, Selection, Snapshot, Widget,
};
use gpui::{
    App, AppContext, Entity, Focusable, FontWeight, HeadlessAppContext, IntoElement, Keystroke,
    Styled, TextStyleRefinement, WindowHandle, div, px, rems, size,
};
use std::{
    error::Error,
    fmt,
    sync::Arc,
    time::{Duration, Instant},
};

const FILE_SIZE: usize = 1 << 20;
const DECORATIONS: usize = 5_000;
const WARM_UP: usize = 200;
const KEYSTROKES: usize = 2_000;
const TYPED: &str = "the quick brown fox, jumps over the lazy dog. ";

#[derive(Clone, Copy)]
enum Scenario {
    /// The decorations only move along with the text.
    Mapped,
    /// Something also computes all 5,000 decorations again after every keystroke.
    Replaced,
    /// The whole screen is covered by one paragraph.
    LongParagraph,
}

impl fmt::Display for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Mapped => "decorations move with the text",
            Self::Replaced => "decorations are also set again",
            Self::LongParagraph => "typing in a 10 KB paragraph",
        })
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let runs = std::env::args()
        .skip(1)
        .find_map(|argument| argument.parse().ok())
        .unwrap_or(5);
    let text_system = gpui_platform::current_platform(true).text_system();
    println!("{KEYSTROKES} keystrokes per run, times in ms");
    println!("{:39}{:^21}{:^21}{:^14}", "", "elapsed", "cpu", "cpu p50");
    println!(
        "{:32} {:>4} {:>6} {:>6} {:>6}  {:>6} {:>6} {:>6}  {:>6} {:>6}",
        "scenario", "run", "p50", "p99", "max", "p50", "p99", "max", "edit", "frame"
    );
    for scenario in [
        Scenario::Mapped,
        Scenario::Replaced,
        Scenario::LongParagraph,
    ] {
        for run in 1..=runs {
            let mut cx = HeadlessAppContext::new(text_system.clone());
            let session = Session::open(scenario, &mut cx)?;
            let samples = session.measure(&mut cx)?;
            println!("{:32} {run:>4} {samples}", scenario.to_string());
            if run == runs {
                println!("    {}\n", cx.update(|cx| session.describe(cx)));
            }
        }
    }
    Ok(())
}

struct Session {
    scenario: Scenario,
    window: WindowHandle<Editor>,
    editor: Entity<Editor>,
    layer: LayerId,
}

struct Samples {
    elapsed: Vec<Duration>,
    cpu: Vec<Duration>,
    edit: Vec<Duration>,
    frame: Vec<Duration>,
}

impl Session {
    fn open(scenario: Scenario, cx: &mut HeadlessAppContext) -> Result<Self, Box<dyn Error>> {
        let buffer = Buffer::new(&file(scenario));
        let snapshot = buffer.snapshot();
        let decorations = DecorationSet::new(&snapshot, decorations(&snapshot))?;
        let middle = snapshot.line_range(snapshot.row_at(snapshot.len() / 2)).end;
        cx.update(editor::bind_default_keys);
        let window = cx.open_window(size(px(1200.), px(900.)), |window, cx| {
            let buffer = cx.new(|_| buffer);
            let style = EditorStyle {
                max_text_width: Some(px(760.)),
                ..EditorStyle::default()
            };
            cx.new(|cx| Editor::new(buffer, style, window, cx))
        })?;
        let (editor, layer) = cx.update(|cx| {
            window.update(cx, |editor, window, cx| {
                window.focus(&editor.focus_handle(cx), cx);
                window.activate_window();
                let layer = editor.add_decoration_layer(0);
                editor.set_decorations(layer, decorations, cx);
                editor.set_selections(Selection::caret(middle), cx);
                (cx.entity(), layer)
            })
        })?;
        cx.run_until_parked();
        Ok(Self {
            scenario,
            window,
            editor,
            layer,
        })
    }

    /// What a frame contains, to check that the benchmark does the work it claims to do.
    fn describe(&self, cx: &App) -> String {
        let editor = self.editor.read(cx);
        let text = editor.snapshot();
        let visible = editor.visible_range().unwrap_or_default();
        let decorations = editor.decorations(self.layer);
        let count = decorations.map_or(0, DecorationSet::len);
        let on_screen = decorations.map_or(0, |set| set.touching(visible.clone()).count());
        format!(
            "{} bytes with {count} decorations; on the screen: {} bytes, {} lines, {on_screen} decorations",
            text.len(),
            visible.len(),
            text.row_at(visible.end) + 1 - text.row_at(visible.start),
        )
    }

    fn measure(&self, cx: &mut HeadlessAppContext) -> Result<Samples, Box<dyn Error>> {
        let mut samples = Samples {
            elapsed: Vec::with_capacity(KEYSTROKES),
            cpu: Vec::with_capacity(KEYSTROKES),
            edit: Vec::with_capacity(KEYSTROKES),
            frame: Vec::with_capacity(KEYSTROKES),
        };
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
            let before = cx.update(|cx| self.state(cx));
            let key = key.clone();
            let start = Instant::now();
            let cpu_start = ThreadTime::now();
            let edited = cx.update_window(self.window.into(), |_, window, cx| {
                window.dispatch_keystroke(key, cx);
                if matches!(self.scenario, Scenario::Replaced) {
                    self.replace_decorations(cx)?;
                }
                Ok::<_, DecorationError>(cpu_start.elapsed())
            })??;
            let cpu = cpu_start.elapsed();
            let elapsed = start.elapsed();
            let after = cx.update(|cx| self.state(cx));
            if after.len.abs_diff(before.len) != 1 || !after.caret_is_visible {
                return Err(
                    format!("keystroke {index} was not drawn: {before:?} {after:?}").into(),
                );
            }
            if index >= WARM_UP {
                samples.elapsed.push(elapsed);
                samples.cpu.push(cpu);
                samples.edit.push(edited);
                samples.frame.push(cpu - edited);
            }
            cx.advance_clock(Duration::from_millis(90));
        }
        Ok(samples)
    }

    fn replace_decorations(&self, cx: &mut App) -> Result<(), DecorationError> {
        self.editor.update(cx, |editor, cx| {
            let same = editor
                .decorations(self.layer)
                .into_iter()
                .flat_map(DecorationSet::iter)
                .map(|decoration| decoration.to_decoration());
            let set = DecorationSet::new(editor.snapshot(), same)?;
            editor.set_decorations(self.layer, set, cx);
            Ok(())
        })
    }

    fn state(&self, cx: &App) -> State {
        let editor = self.editor.read(cx);
        let caret = editor.selections().primary().head;
        State {
            len: editor.snapshot().len(),
            caret_is_visible: editor.caret_bounds(caret, Bias::Left).is_some(),
        }
    }
}

#[derive(Debug)]
struct State {
    len: usize,
    caret_is_visible: bool,
}

impl fmt::Display for Samples {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let at = |samples: &[Duration], quantile: f64| {
            let mut sorted = samples.to_vec();
            sorted.sort_unstable();
            let index = ((sorted.len() - 1) as f64 * quantile).round() as usize;
            sorted[index].as_secs_f64() * 1000.
        };
        write!(
            f,
            "{:>6.2} {:>6.2} {:>6.2}  {:>6.2} {:>6.2} {:>6.2}  {:>6.2} {:>6.2}",
            at(&self.elapsed, 0.5),
            at(&self.elapsed, 0.99),
            at(&self.elapsed, 1.),
            at(&self.cpu, 0.5),
            at(&self.cpu, 0.99),
            at(&self.cpu, 1.),
            at(&self.edit, 0.5),
            at(&self.frame, 0.5),
        )
    }
}

/// A Markdown-like file with paragraphs of different lengths.
fn file(scenario: Scenario) -> String {
    let words = [
        "plain",
        "words",
        "of",
        "a",
        "note",
        "with",
        "several",
        "sentences",
        "and",
        "commas,",
        "links",
        "é",
        "to",
        "other",
        "notes.",
    ];
    let mut text = String::with_capacity(FILE_SIZE + 1024);
    let mut paragraph = 0;
    while text.len() < FILE_SIZE {
        if paragraph % 8 == 0 {
            text.push_str("## A heading for the next part\n\n");
        }
        for word in 0..20 + (paragraph * 37) % 90 {
            text.push_str(words[(word * 7 + paragraph) % words.len()]);
            text.push(' ');
        }
        text.push_str("\n\n");
        paragraph += 1;
    }
    if matches!(scenario, Scenario::LongParagraph) {
        let middle = text[..text.len() / 2].rfind('\n').unwrap_or_default();
        text.insert_str(middle, &"a long paragraph in one line ".repeat(350));
    }
    text
}

/// Spreads decorations of every kind evenly over the text.
fn decorations(text: &Snapshot) -> Vec<Decoration> {
    let bold = Arc::new(MarkStyle {
        text: TextStyleRefinement {
            font_weight: Some(FontWeight::BOLD),
            ..TextStyleRefinement::default()
        },
        ..MarkStyle::default()
    });
    let heading = Arc::new(LineStyle {
        text: TextStyleRefinement {
            font_size: Some(rems(1.6).into()),
            ..TextStyleRefinement::default()
        },
        ..LineStyle::default()
    });
    let square = |key: usize| {
        Widget::new(("square", key), |_, _, _| {
            div().size(px(14.)).into_any_element()
        })
        .estimated_size(size(px(14.), px(14.)))
    };
    let step = text.len() / DECORATIONS;
    (0..DECORATIONS)
        .map(|index| {
            let offset = text.clip_offset(index * step + step / 2, Bias::Left);
            let start = text.previous_word_start(offset);
            let end = text.next_word_end(start);
            let line = text.line_range(text.row_at(start)).start;
            match index % 5 {
                0 => Decoration::hide(start..end).revealed_by(start..end),
                1 | 2 => Decoration::mark(start..end, bold.clone()),
                3 => Decoration::inline(start, 1, square(index)),
                _ if index % 50 == 4 => Decoration::block_below(line, square(index)),
                _ => Decoration::line(line, heading.clone()),
            }
        })
        .collect()
}
