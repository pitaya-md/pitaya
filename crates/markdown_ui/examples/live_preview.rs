//! Opens a note in the editor with Live Preview.
//!
//! `cargo run -p markdown_ui --example live_preview [--dark] [FILE]` opens a window. With
//! `--screenshot IMAGE [--dark] [--size WIDTH HEIGHT] [--select ANCHOR HEAD] [FILE]` the first
//! screen is drawn off screen and saved instead, with a selection between two byte offsets.

use css::ColorScheme;
use editor::{Buffer, Editor, Selection, bind_default_keys};
use gpui::{
    App, AppContext, Bounds, Context, Entity, Focusable, HeadlessAppContext, IntoElement,
    ParentElement, Pixels, Render, Resource, Size, Styled, Window, WindowBounds, WindowOptions,
    div, px, size,
};
use markdown_ui::{LivePreview, MarkdownStyle};
use std::{
    error::Error,
    path::{Path, PathBuf},
    sync::Arc,
};
use theme::Theme;

struct Arguments {
    file: PathBuf,
    scheme: ColorScheme,
    size: Size<Pixels>,
    selection: Option<Selection>,
    screenshot: Option<PathBuf>,
}

impl Arguments {
    fn parse(mut arguments: impl Iterator<Item = String>) -> Result<Self, Box<dyn Error>> {
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/sample/nota.md");
        let mut parsed = Self {
            file: sample,
            scheme: ColorScheme::Light,
            size: size(px(860.), px(900.)),
            selection: None,
            screenshot: None,
        };
        while let Some(argument) = arguments.next() {
            let mut next = || {
                arguments
                    .next()
                    .ok_or(format!("{argument} needs another value"))
            };
            match argument.as_str() {
                "--dark" => parsed.scheme = ColorScheme::Dark,
                "--screenshot" => parsed.screenshot = Some(next()?.into()),
                "--size" => parsed.size = size(px(next()?.parse()?), px(next()?.parse()?)),
                "--select" => {
                    parsed.selection = Some(Selection::new(next()?.parse()?, next()?.parse()?));
                }
                file => parsed.file = file.into(),
            }
        }
        Ok(parsed)
    }
}

struct Example {
    editor: Entity<Editor>,
    _preview: Entity<LivePreview>,
}

impl Example {
    fn new(
        text: &str,
        folder: PathBuf,
        scheme: ColorScheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let style = Arc::new(MarkdownStyle::new(Theme::builtin(scheme), cx));
        let buffer = cx.new(|_| Buffer::new(text));
        let editor = cx.new(|cx| Editor::new(buffer, style.editor_style().clone(), window, cx));
        window.focus(&editor.focus_handle(cx), cx);
        let resolve_image = move |destination: &str| {
            if destination.contains("://") {
                return Some(Resource::Uri(destination.to_owned().into()));
            }
            let path = folder.join(destination);
            path.is_file().then(|| Resource::Path(path.into()))
        };
        Self {
            _preview: cx.new(|cx| LivePreview::new(editor.clone(), style, resolve_image, cx)),
            editor,
        }
    }
}

impl Render for Example {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.editor.clone())
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments = Arguments::parse(std::env::args().skip(1))?;
    let text = std::fs::read_to_string(&arguments.file)?;
    let folder = arguments
        .file
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf);
    match arguments.screenshot.clone() {
        Some(image) => save_screenshot(&image, &text, folder, &arguments),
        None => {
            open_window(text, folder, arguments);
            Ok(())
        }
    }
}

fn open_window(text: String, folder: PathBuf, arguments: Arguments) {
    gpui_platform::application().run(move |cx: &mut App| {
        native_ui::init(cx);
        bind_default_keys(cx);
        markdown_ui::bind_default_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, arguments.size, cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        let opening = cx.open_window(options, move |window, cx| {
            cx.new(|cx| Example::new(&text, folder, arguments.scheme, window, cx))
        });
        cx.spawn(async move |cx| match opening.await {
            Ok(_) => cx.update(|cx| cx.activate(true)),
            Err(error) => {
                eprintln!("cannot open a window: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
}

fn save_screenshot(
    image: &Path,
    text: &str,
    folder: PathBuf,
    arguments: &Arguments,
) -> Result<(), Box<dyn Error>> {
    let text_system = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(native_ui::init);
    let window = cx.open_window(arguments.size, |window, cx| {
        cx.new(|cx| Example::new(text, folder, arguments.scheme, window, cx))
    })?;
    if let Some(selection) = arguments.selection {
        cx.update(|cx| {
            window.update(cx, |example, _, cx| {
                example.editor.update(cx, |editor, cx| {
                    editor.set_selections(selection, cx);
                });
            })
        })?;
    }
    cx.run_until_parked();
    cx.capture_screenshot(window.into())?.save(image)?;
    println!("saved {}", image.display());
    Ok(())
}
