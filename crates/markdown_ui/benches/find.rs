//! Time to find and replace in a note of 1 MB that the live preview decorates.
//!
//! `cargo bench -p markdown_ui --bench find [-- RUNS]`
//!
//! A key counts until the frame with every match marked is complete, so searches that finish in the
//! background count whole.

use css::ColorScheme;
use editor::{Buffer, Editor};
use gpui::{App, AppContext, Entity, Focusable, HeadlessAppContext, Keystroke, px, size};
use markdown_ui::{LivePreview, MarkdownStyle, NoteEditor};
use std::{
    error::Error,
    sync::Arc,
    time::{Duration, Instant},
};
use theme::Theme;

const NOTE_LEN: usize = 1 << 20;
const DAY: &str = "## Monday\n\nA **bold** word, a [link](https://example.org) and `code`.\n\n\
- [ ] A task for the garden\n- An item with *emphasis*\n\nThe day went by like any other day.\n\n";

fn main() -> Result<(), Box<dyn Error>> {
    let runs = std::env::args().skip(1).find_map(|run| run.parse().ok());
    let mut steps: Vec<(&str, Vec<Duration>)> = Vec::new();
    for _ in 0..runs.unwrap_or(5) {
        for (index, (name, time)) in measure()?.into_iter().enumerate() {
            match steps.get_mut(index) {
                Some((_, times)) => times.push(time),
                None => steps.push((name, vec![time])),
            }
        }
    }
    println!("{:32} {:>8} {:>8}", "times in ms", "least", "median");
    for (name, mut times) in steps {
        times.sort_unstable();
        let ms = |time: Duration| time.as_secs_f64() * 1000.;
        let median = times[times.len() / 2];
        println!("{name:32} {:>8.2} {:>8.2}", ms(times[0]), ms(median));
    }
    Ok(())
}

fn measure() -> Result<Vec<(&'static str, Duration)>, Box<dyn Error>> {
    let note = DAY.repeat(NOTE_LEN / DAY.len());
    let mut cx = HeadlessAppContext::new(gpui_platform::current_platform(true).text_system());
    cx.allow_parking();
    let mut editor: Option<Entity<Editor>> = None;
    let window = cx.open_window(size(px(900.), px(800.)), |window, cx| {
        ui::init(cx);
        markdown_ui::bind_default_keys(cx);
        let view = open(&note, window, cx);
        editor = Some(view.read(cx).editor().clone());
        view
    })?;
    let editor = editor.ok_or("the window has no editor")?;
    cx.run_until_parked();

    let mut steps = Vec::new();
    for (name, keys) in [
        ("open the bar", "cmd-alt-f"),
        ("type d", "d"),
        ("type a", "a"),
        ("type y", "y"),
        ("go to the next match", "cmd-g"),
        ("go to the next match again", "cmd-g"),
    ] {
        steps.push((name, press(&mut cx, window.into(), keys)?));
    }
    let count = cx.update(|cx| editor.read(cx).matches().len());
    println!("{count} matches for “day”");
    press(&mut cx, window.into(), "tab")?;
    for key in ["n", "o", "w", "tab", "tab"] {
        press(&mut cx, window.into(), key)?;
    }
    steps.push(("replace them all", press(&mut cx, window.into(), "space")?));
    steps.push(("undo", press(&mut cx, window.into(), "cmd-z")?));
    let restored = cx.update(|cx| editor.read(cx).snapshot().to_string());
    if restored != note {
        return Err("the note is different after undo".into());
    }
    Ok(steps)
}

fn open(note: &str, window: &mut gpui::Window, cx: &mut App) -> Entity<NoteEditor> {
    let theme = Theme::builtin(ColorScheme::Light);
    let style = Arc::new(MarkdownStyle::new(theme, cx));
    let buffer = cx.new(|_| Buffer::new(note));
    let look = style.editor_style().clone();
    let editor = cx.new(|cx| Editor::new(buffer, look, window, cx));
    let preview = cx.new(|cx| LivePreview::new(editor.clone(), style, |_| None, cx));
    window.activate_window();
    window.focus(&editor.focus_handle(cx), cx);
    cx.new(|cx| NoteEditor::new(editor, Some(preview), window, cx))
}

fn press(
    cx: &mut HeadlessAppContext,
    window: gpui::AnyWindowHandle,
    key: &'static str,
) -> Result<Duration, Box<dyn Error>> {
    let keystroke = Keystroke::parse(key).map_err(|error| error.to_string())?;
    let started = Instant::now();
    cx.update_window(window, |_, window, cx| {
        window.dispatch_keystroke(keystroke.clone(), cx);
        let released = gpui::KeyUpEvent { keystroke };
        window.dispatch_event(gpui::PlatformInput::KeyUp(released), cx);
        window.draw(cx).clear(cx);
    })?;
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| window.draw(cx).clear(cx))?;
    Ok(started.elapsed())
}
