use std::{cell::RefCell, rc::Rc, time::Duration};

use diagram_ui::{Diagrams, DrawingBoard, State};
use editor::Selection;
use gpui::{
    App, ClipboardItem, Entity, Global, Image, ImageFormat, InputEvent, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, TestAppContext, WeakEntity,
};
use test_window::TestWindow;
use workspace::Commands;

fn block(width: u32) -> String {
    format!(
        r##"```pitaya-draw
{{"schema":"pitaya.drawing","version":1,"engine":"excalidraw","id":"a","title":"Plan","updatedAt":"","scene":{{"elements":[{{"id":"r","type":"rectangle","x":0,"y":0,"width":{width},"height":60,"strokeColor":"#1e1e1e"}}],"appState":{{}},"files":{{}}}}}}
```"##
    )
}

fn settle(window: &TestWindow, cx: &mut TestAppContext) {
    for _ in 0..4 {
        cx.executor().advance_clock(Duration::from_secs(1));
        window.update(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn open(note: &str, cx: &mut TestAppContext) -> (TestWindow, Entity<Diagrams>) {
    let made = Rc::new(RefCell::new(None));
    let slot = made.clone();
    let start = move |cx: &mut App| {
        start_boards(cx);
        cx.observe_new::<Diagrams>(move |_, _, cx| {
            slot.borrow_mut().replace(cx.entity());
        })
        .detach();
    };
    let window = TestWindow::new(&[("n.md", note)], start, cx);
    window.open_note("n.md", cx);
    settle(&window, cx);
    let diagrams = made.borrow_mut().take().expect("the note has pictures");
    (window, diagrams)
}

#[gpui::test]
fn a_note_shows_its_drawings_and_stays_as_it_is(cx: &mut TestAppContext) {
    let unclosed = "```pitaya-draw\n{";
    let note = |width| {
        let quoted = block(20).replace('\n', "\n> ");
        let broken = "```pitaya-draw\n{}\n```";
        format!(
            "Text\n\n{}\n\n> {quoted}\n\n{broken}\n\n{unclosed}",
            block(width)
        )
    };
    let (window, diagrams) = open(&note(100), cx);
    let shown = |cx: &TestAppContext| {
        diagrams.read_with(cx, |diagrams, cx| {
            let views = diagrams.views().map(|view| {
                let view = view.read(cx);
                let is_broken = matches!(view.state(), State::Broken(_));
                (is_broken, view.painted().map(|size| size.width.0))
            });
            views.collect::<Vec<_>>()
        })
    };
    let before = shown(cx);
    let [(false, Some(first)), (false, Some(quoted)), (true, None)] = before[..] else {
        panic!("{before:?}");
    };
    assert!(first > quoted);
    assert_eq!(window.text(cx), note(100));

    window.write_outside("n.md", &note(200), cx);
    settle(&window, cx);
    let after = shown(cx);
    assert!(after[0].1 > Some(first), "{after:?}");
    assert_eq!(after[1..], before[1..]);
}

#[derive(Default)]
struct Boards(Vec<WeakEntity<DrawingBoard>>);

impl Global for Boards {}

fn start_boards(cx: &mut App) {
    assert!(diagram_ui::init(cx).is_ok());
    cx.set_global(Boards::default());
    cx.observe_new::<DrawingBoard>(|_, _, cx| {
        let board = cx.weak_entity();
        cx.global_mut::<Boards>().0.push(board);
    })
    .detach();
}

/// The board that opened last and still shows.
fn board(cx: &TestAppContext) -> Option<Entity<DrawingBoard>> {
    cx.read(|cx| {
        let boards = cx.global::<Boards>().0.iter().rev();
        boards.filter_map(|board| board.upgrade()).next()
    })
}

fn put_caret(window: &TestWindow, caret: usize, cx: &mut TestAppContext) {
    let note = window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note();
        note.map(|note| note.read(cx).editor().clone())
    });
    note.expect("the note shows").update(cx, |editor, cx| {
        editor.set_selections(Selection::caret(caret), cx);
    });
}

fn run(command: &str, window: &TestWindow, cx: &mut TestAppContext) {
    window.update(cx, |_, window, cx| {
        let command = Commands::get(command, cx).expect("a command");
        let action = command.action().boxed_clone();
        window.dispatch_action(action, cx);
    });
    settle(window, cx);
}

fn drag(
    window: &TestWindow,
    board: &Entity<DrawingBoard>,
    [from, to]: [(f64, f64); 2],
    cx: &mut TestAppContext,
) {
    let [from, to] = [from, to].map(|place| {
        let position = board.read_with(cx, |board, _| board.position_of(place));
        position.expect("the canvas shows")
    });
    window.update(cx, |_, window, cx| {
        let modifiers = Modifiers::default();
        let button = MouseButton::Left;
        let press = MouseDownEvent {
            button,
            position: from,
            modifiers,
            click_count: 1,
            first_mouse: false,
        };
        window.dispatch_event(press.to_platform_input(), cx);
        let drag = MouseMoveEvent {
            position: to,
            pressed_button: Some(button),
            modifiers,
        };
        window.dispatch_event(drag.to_platform_input(), cx);
        let release = MouseUpEvent {
            button,
            position: to,
            modifiers,
            click_count: 1,
        };
        window.dispatch_event(release.to_platform_input(), cx);
    });
    settle(window, cx);
}

#[gpui::test]
fn a_new_drawing_is_drawn_and_kept_in_the_note(cx: &mut TestAppContext) {
    let window = TestWindow::new(
        &[("n.md", "Before\n\n```\ncode\n```\n\nAfter")],
        start_boards,
        cx,
    );
    window.open_note("n.md", cx);
    put_caret(&window, "Before\n\n```\nco".len(), cx);
    run("format.drawing", &window, cx);
    let board = board(cx).expect("the board shows");
    let elements = |cx: &TestAppContext| board.read_with(cx, |it, _| it.sheet().ids().count());

    window.keys("r", cx);
    drag(&window, &board, [(-100., -50.), (0., 50.)], cx);
    window.keys("p", cx);
    drag(&window, &board, [(50., 0.), (150., 60.)], cx);
    assert_eq!(elements(cx), 2);
    let text = window.vault(cx);
    let text = text.read_with(cx, |vault, cx| {
        let mut documents = vault.unsaved_documents(cx);
        let document = documents.next().map(|document| document.read(cx));
        document.map(|it| it.buffer().read(cx).snapshot().to_string())
    });
    let on_disk = window.on_disk("n.md");
    let text = text.or(on_disk).expect("the note");
    assert!(
        text.starts_with("Before\n\n```\ncode\n```\n\n```pitaya-draw\n") && text.ends_with("After"),
        "{text}"
    );
    assert!(text.contains(r#""type":"rectangle""#) && text.contains(r#""type":"freedraw""#));

    let is_mac = cfg!(target_os = "macos");
    window.keys(if is_mac { "cmd-z" } else { "ctrl-z" }, cx);
    settle(&window, cx);
    assert_eq!(elements(cx), 1);
    window.keys("v", cx);
    drag(&window, &board, [(-100., 0.), (-60., 0.)], cx);
    settle(&window, cx);
    assert!(board.read_with(cx, |board, _| board.is_painted()));
    let bounds = board.read_with(cx, |board, _| board.sheet().bounds(None));
    assert_eq!(bounds, Some([-60., -50., 40., 50.]));

    let outside = window
        .on_disk("n.md")
        .expect("the note")
        .replace("Before", "Since");
    window.write_outside("n.md", &outside, cx);
    settle(&window, cx);
    window.keys("backspace", cx);
    settle(&window, cx);
    assert_eq!(elements(cx), 0);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(
        saved.starts_with("Since") && saved.contains(r#""elements":[]"#),
        "{saved}"
    );
}

#[gpui::test]
fn a_new_drawing_breaks_no_block_around_the_caret(cx: &mut TestAppContext) {
    let body = "```\ncode\n```";
    let blocks = [
        ("---\ntitle: A\n---", vec![0, 5, 13]),
        (body, vec![0, 2, 5, body.len()]),
        ("> ```\n> code\n> ```", vec![0, 3]),
        ("| a |\n| - |\n| b |", vec![0, 8]),
    ];
    let mut notes = Vec::new();
    for (block, carets) in blocks {
        for caret in carets {
            let (note, caret) = if block.starts_with("---") {
                (format!("{block}\n\nAfter"), caret)
            } else {
                (format!("Before\n\n{block}\n\nAfter"), caret + 8)
            };
            notes.push((format!("{}.md", notes.len()), note, block, caret));
        }
    }
    let files: Vec<_> = notes
        .iter()
        .map(|(path, note, ..)| (path.as_str(), note.as_str()))
        .collect();
    let window = TestWindow::new(&files, start_boards, cx);
    for (path, _, block, caret) in &notes {
        window.open_note(path, cx);
        put_caret(&window, *caret, cx);
        run("format.drawing", &window, cx);
        window.save(cx);
        let saved = window.on_disk(path).expect("the note");
        let (before, _) = saved.split_once("\n```pitaya-draw\n").expect("a drawing");
        assert!(before.trim_end().ends_with(block), "{caret}: {saved}");
        assert!(saved.ends_with("\nAfter"), "{caret}: {saved}");
    }
}

#[gpui::test]
fn the_window_over_the_note_keeps_text_and_copies(cx: &mut TestAppContext) {
    let (window, diagrams) = open(&block(200), cx);
    let view = diagrams.read_with(cx, |diagrams, _| diagrams.views().next().cloned());
    window.update(cx, |_, window, cx| {
        let view = view.expect("the drawing");
        view.update(cx, |view, cx| view.open_board(false, window, cx));
    });
    settle(&window, cx);
    let shown = board(cx).expect("the board shows");
    let [duplicate, copy_and_paste] = if cfg!(target_os = "macos") {
        ["cmd-d", "cmd-c cmd-v"]
    } else {
        ["ctrl-d", "ctrl-c ctrl-v"]
    };

    drag(&window, &shown, [(100., 0.), (100., 0.)], cx);
    window.keys(duplicate, cx);
    let count = shown.read_with(cx, |board, _| board.sheet().ids().count());
    assert_eq!(count, 2);
    window.keys(copy_and_paste, cx);
    let (count, new) = shown.read_with(cx, |board, _| {
        (board.sheet().ids().count(), board.selected().len())
    });
    assert_eq!((count, new), (3, 1));
    window.keys("backspace", cx);

    drag(&window, &shown, [(100., 0.), (100., 0.)], cx);
    window.keys("enter", cx);
    settle(&window, cx);
    window.typed("Some words", cx);
    // The app can end now, which saves the notes and does not know of the board.
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains(r#""originalText":"Some words""#), "{saved}");
    drop(shown);
    window.keys("escape", cx);
    settle(&window, cx);
    window.keys("escape", cx);
    settle(&window, cx);
    assert!(
        board(cx).is_some(),
        "the first one only leaves the selection"
    );
    window.keys("escape", cx);
    settle(&window, cx);
    assert!(board(cx).is_none(), "the window is closed");
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains(r#""originalText":"Some words""#), "{saved}");
}

/// Opens the first drawing of the note in a window over it.
fn open_first(note: &str, cx: &mut TestAppContext) -> (TestWindow, Entity<DrawingBoard>) {
    let (window, diagrams) = open(note, cx);
    let view = diagrams.read_with(cx, |diagrams, _| diagrams.views().next().cloned());
    window.update(cx, |_, window, cx| {
        let view = view.expect("the drawing");
        view.update(cx, |view, cx| view.open_board(false, window, cx));
    });
    settle(&window, cx);
    let board = board(cx).expect("the board shows");
    (window, board)
}

#[gpui::test]
fn text_that_is_being_written_stays_when_its_shape_goes(cx: &mut TestAppContext) {
    let (window, board) = open_first(&block(200), cx);
    drag(&window, &board, [(100., 0.), (100., 0.)], cx);
    window.keys("enter", cx);
    settle(&window, cx);
    window.typed("Some words", cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains("Some words"), "{saved}");

    let start = saved.find(r#""elements":["#).expect("elements");
    let end = saved.find(r#"],"appState""#).expect("the end");
    let mut outside = saved;
    outside.replace_range(start..end, r#""elements":["#);
    window.write_outside("n.md", &outside, cx);
    settle(&window, cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains("Some words"), "{saved}");
    assert!(!saved.contains("rectangle"), "{saved}");
    window.typed("!", cx);
    window.keys("escape", cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains("Some words!"), "{saved}");
}

#[gpui::test]
fn a_picture_is_pasted_and_gets_a_link(cx: &mut TestAppContext) {
    let (window, board) = open_first(&block(100), cx);
    let gif =
        b"GIF89a\x01\0\x01\0\x80\0\0\0\0\0\xff\xff\xff,\0\0\0\0\x01\0\x01\0\0\x02\x02D\x01\0;";
    let picture = Image::from_bytes(ImageFormat::Gif, gif.to_vec());
    cx.write_to_clipboard(ClipboardItem::new_image(&picture));
    let is_mac = cfg!(target_os = "macos");
    window.keys(if is_mac { "cmd-v" } else { "ctrl-v" }, cx);
    settle(&window, cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains("data:image/gif;base64,"), "{saved}");
    let selected = board.read_with(cx, |board, _| board.selected().len());
    assert_eq!(selected, 1);

    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><path d="M0 0h9v9"/></svg>"#;
    cx.write_to_clipboard(ClipboardItem::new_string(svg.into()));
    window.keys(if is_mac { "cmd-v" } else { "ctrl-v" }, cx);
    settle(&window, cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains("data:image/svg+xml;base64,"), "{saved}");

    window.keys(if is_mac { "cmd-k" } else { "ctrl-k" }, cx);
    window.typed("https://example.com", cx);
    window.keys("enter", cx);
    settle(&window, cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(saved.contains(r#""link":"https://example.com""#), "{saved}");
    assert_eq!(cx.opened_url(), None);
    window.click("drawing-link-0", cx);
    settle(&window, cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com"));
    assert!(!window.shows("drawing-canvas", cx));
}

#[gpui::test]
fn an_old_drawing_is_changed_and_keeps_its_names(cx: &mut TestAppContext) {
    let old = include_str!("../../../drawing/tests/files/right-angles.json").trim();
    let (window, board) = open_first(
        &format!("Before\n\n```cortex-draw\n{old}\n```\n\nAfter"),
        cx,
    );
    let before = board.read_with(cx, |board, _| board.sheet().ids().count());
    window.keys("r", cx);
    drag(&window, &board, [(0., 0.), (50., 50.)], cx);
    window.save(cx);
    let saved = window.on_disk("n.md").expect("the note");
    assert!(
        saved.starts_with("Before\n\n```cortex-draw\n{\"schema\": \"cortex.drawing\""),
        "{saved}"
    );
    assert!(saved.ends_with("\n```\n\nAfter"), "{saved}");
    let after = board.read_with(cx, |board, _| board.sheet().ids().count());
    assert_eq!(after, before + 1);
    assert!(!saved.contains("pitaya"), "{saved}");
}
