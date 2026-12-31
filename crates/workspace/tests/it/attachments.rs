//! Pictures and files that are pasted or dropped into a note.

use std::{fs, path::PathBuf};

use editor::Bias;
use gpui::{
    ClipboardEntry, ClipboardItem, ClipboardString, ExternalPaths, FileDropEvent, Image,
    ImageFormat, Pixels, Point, TestAppContext, VisualTestContext,
};
use markdown_ui::actions::InsertImage;
use pretty_assertions::assert_eq;

use crate::{
    find::editor,
    support::{TestWindow, text},
};

fn paste(
    window: &TestWindow,
    entries: impl IntoIterator<Item = ClipboardEntry>,
    cx: &mut TestAppContext,
) {
    cx.write_to_clipboard(ClipboardItem {
        entries: entries.into_iter().collect(),
    });
    window.keys("secondary-v", cx);
    cx.run_until_parked();
}

fn picture() -> ClipboardEntry {
    ClipboardEntry::Image(Image::from_bytes(ImageFormat::Png, b"picture".to_vec()))
}

fn files(paths: impl IntoIterator<Item = PathBuf>) -> ExternalPaths {
    ExternalPaths(paths.into_iter().collect())
}

fn note(window: &TestWindow, cx: &TestAppContext) -> String {
    text(&window.document(cx), cx)
}

/// The files of the vault whose names start with `paste-`.
fn pasted(window: &TestWindow, folder: &str) -> Vec<String> {
    let entries = fs::read_dir(window.folder.path().join(folder)).unwrap();
    let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    names.filter(|name| name.starts_with("paste-")).collect()
}

#[gpui::test]
fn a_pasted_picture_is_saved_beside_the_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("x/a.md", "see ")], cx);
    window.open_note("x/a.md", cx);
    window.keys("cmd-down", cx);
    paste(&window, [picture()], cx);
    let saved = pasted(&window, "x");
    let [name] = saved.as_slice() else {
        panic!("{saved:?}");
    };
    assert_eq!(note(&window, cx), format!("see ![{name}](./{name})"));
    assert_eq!(window.on_disk(&format!("x/{name}")).unwrap(), "picture");
    window.typed("!", cx);
    assert!(note(&window, cx).ends_with(")!"));
    window.keys("secondary-z secondary-z", cx);
    assert_eq!(note(&window, cx), "see ");
}

#[gpui::test]
fn chosen_pictures_go_into_the_cell_with_the_caret(cx: &mut TestAppContext) {
    let table = "| a | b |\n|---|---|\n| c |";
    let window = TestWindow::new(&[("a.md", &format!("{table}  |"))], cx);
    window.open_note("a.md", cx);
    let outside = tempfile::tempdir().unwrap();
    let chosen = ["one.png", "two.png"].map(|name| outside.path().join(name));
    chosen.iter().for_each(|file| fs::write(file, "x").unwrap());
    window.keys("cmd-down", cx);
    window.act(InsertImage, cx);
    cx.simulate_path_prompt_response(|_| Some(chosen.to_vec()));
    cx.run_until_parked();
    let pictures = "![one.png](./one.png) ![two.png](./two.png)";
    assert_eq!(
        note(&window, cx).replacen(pictures, "", 1),
        format!("{table}  |")
    );
    assert_eq!(window.on_disk("one.png").unwrap(), "x");
}

#[gpui::test]
fn dropped_files_go_where_the_pointer_is_and_replace_nothing(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "one two"), ("photo 1.png", "old")], cx);
    window.open_note("a.md", cx);
    let outside = tempfile::tempdir().unwrap();
    let from = |name: &str| outside.path().join(name);
    fs::write(from("photo 1.png"), "new").unwrap();
    fs::write(from("plan.pdf"), "plan").unwrap();
    let inside = window.folder.path().join("photo 1.png");
    let place = editor(&window, cx).read_with(cx, |editor, _| {
        editor.caret_bounds(4, Bias::Right).unwrap().center()
    });
    drop_at(
        &window,
        place,
        files([from("photo 1.png"), from("plan.pdf"), inside]),
        cx,
    );
    let links = [
        "![photo 1 2.png](./photo%201%202.png)",
        "[plan.pdf](./plan.pdf)",
        "![photo 1.png](./photo%201.png)",
    ];
    assert_eq!(note(&window, cx), format!("one {}two", links.join("\n")));
    assert_eq!(window.on_disk("photo 1.png").unwrap(), "old");
    assert_eq!(window.on_disk("photo 1 2.png").unwrap(), "new");
}

#[cfg(target_os = "linux")]
#[gpui::test]
fn copied_files_are_attached_and_other_paths_stay_text(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "")], cx);
    window.open_note("a.md", cx);
    let outside = tempfile::Builder::new().prefix("copied").tempdir().unwrap();
    let from = |name: &str| outside.path().join(name).display().to_string();
    fs::write(from("photo 1.png"), "photo").unwrap();
    fs::write(from("plan.pdf"), "plan").unwrap();
    let copied = [from("photo 1.png"), from("plan.pdf")].join("\n");
    let text = |text: String| ClipboardEntry::String(ClipboardString::new(text));
    paste(&window, [text(copied.clone())], cx);
    let links = "![photo 1.png](./photo%201.png)\n[plan.pdf](./plan.pdf)";
    assert_eq!(note(&window, cx), links);
    assert_eq!(window.on_disk("plan.pdf").unwrap(), "plan");

    let files = fs::read_dir(window.folder.path()).unwrap().count();
    let gone = format!("{copied}\n{}", from("gone.png"));
    let address = format!("file://{}", from("plan.pdf"));
    let hidden = outside.path().join(".private");
    fs::create_dir(&hidden).unwrap();
    let private = [from(".env"), from("id_rsa"), from("run.sh")];
    let private = private.into_iter().chain([from(".private/scan.pdf")]);
    let private = private.inspect(|file| fs::write(file, "secret").unwrap());
    let with_private = format!("{copied}\n{}", from(".env"));
    for words in private.chain([with_private, gone, address]) {
        window.keys("secondary-a backspace", cx);
        paste(&window, [text(words.clone())], cx);
        assert_eq!(note(&window, cx), words);
    }
    assert_eq!(fs::read_dir(window.folder.path()).unwrap().count(), files);
}

fn drop_at(
    window: &TestWindow,
    position: Point<Pixels>,
    paths: ExternalPaths,
    cx: &mut TestAppContext,
) {
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    visual.simulate_event(FileDropEvent::Entered { position, paths });
    visual.simulate_event(FileDropEvent::Pending { position });
    visual.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

#[gpui::test]
fn a_picture_follows_its_file(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "![[sun.png]]\n\nend")], cx);
    let file = window.folder.path().join("sun.png");
    let huge = include_bytes!("../../../picture_limits/src/huge.png");
    fs::write(&file, huge).unwrap();
    window.write_outside("b.md", "", cx);
    window.open_note("a.md", cx);
    window.keys("cmd-down", cx);
    cx.run_until_parked();
    assert!(window.shows("open-picture", cx));

    fs::write(&file, "no picture").unwrap();
    window.write_outside("c.md", "", cx);
    cx.run_until_parked();
    assert!(!window.shows("open-picture", cx));
}

#[gpui::test]
fn plain_text_is_pasted_as_it_is(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "see")], cx);
    window.open_note("a.md", cx);
    let file = window.folder.path().join("a.md");
    let name = ClipboardEntry::String(ClipboardString::new("a.md".into()));
    let address = ClipboardEntry::String(ClipboardString::new("https://example.com".into()));
    let rows = ClipboardEntry::String(ClipboardString::new("a\tb\nc\td".into()));
    let path = file.display().to_string();
    for (entries, expected) in [
        (
            vec![
                name,
                ClipboardEntry::ExternalPaths(files([file.clone(), file])),
            ],
            format!("{path}\n{path}"),
        ),
        (vec![address], "https://example.com".into()),
        (vec![rows], "a\tb\nc\td".into()),
        (vec![picture()], "a\tb\nc\td".into()),
    ] {
        window.keys("secondary-a", cx);
        cx.write_to_clipboard(ClipboardItem { entries });
        window.keys("secondary-shift-v", cx);
        cx.run_until_parked();
        assert_eq!(note(&window, cx), expected);
    }
}
