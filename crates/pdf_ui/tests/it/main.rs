#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use pdf::{
    Launch,
    sample::{LOCKED, SamplePage, sample},
};
use pdf_ui::{PdfEmbeds, PdfLaunch, PdfView, State};
use pretty_assertions::assert_eq;
use std::{cell::RefCell, fs, rc::Rc, time::Duration};
use test_window::TestWindow;

const FIRST: &str = "BT /F 20 Tf 20 150 Td (One two) Tj 0 -30 Td (three) Tj ET";
const SECOND: &str = "BT /F 20 Tf 20 150 Td (Two pages) Tj ET";
const LINK: &str = "<</Subtype/Link/Rect[0 0 300 100]/Dest(end)>>";

fn file() -> String {
    let page = |content| SamplePage {
        content,
        ..SamplePage::default()
    };
    let first = SamplePage {
        annotations: LINK,
        ..page(FIRST)
    };
    sample(&[first, page(SECOND), page(""), page(SECOND)])
}

fn init(cx: &mut gpui::App) {
    cx.set_global(PdfLaunch(Launch::Thread { dies_on: None }));
    pdf_ui::init(cx).unwrap();
}

fn settle(window: &TestWindow, cx: &mut TestAppContext) {
    for _ in 0..4 {
        window.update(cx, |_, window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn open(files: &[(&str, &str)], cx: &mut TestAppContext) -> (TestWindow, Entity<PdfView>) {
    let window = TestWindow::new(files, init, cx);
    window.open_note("a.pdf", cx);
    settle(&window, cx);
    let view = view(&window, cx);
    (window, view)
}

fn view(window: &TestWindow, cx: &TestAppContext) -> Entity<PdfView> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let pane = workspace.pane().read(cx);
        pane.active_item().unwrap().downcast().unwrap()
    })
}

fn page_of(view: &Entity<PdfView>, cx: &TestAppContext) -> usize {
    view.read_with(cx, |view, _| view.place().page)
}

#[gpui::test]
fn text_is_selected_and_copied(cx: &mut TestAppContext) {
    let (window, view) = open(&[("a.pdf", &file())], cx);
    let mut visual = VisualTestContext::from_window(window.shell.into(), cx);
    let bounds = visual.debug_bounds("pdf-page-1").unwrap();
    let scale = bounds.size.width / px(300.);
    let on_page = |x: f32, y: f32| bounds.origin + point(px(x * scale), px(y * scale));
    let (start, end) = (on_page(62., 45.), on_page(280., 75.));
    let (left, none) = (gpui::MouseButton::Left, gpui::Modifiers::none());
    visual.simulate_mouse_down(start, left, none);
    visual.simulate_mouse_move(end, left, none);
    visual.simulate_mouse_up(end, left, none);
    window.keys("cmd-c", cx);
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.unwrap(), "two\nthree");
    window.keys("cmd-a", cx);
    settle(&window, cx);
    let all = view.read_with(cx, |view, cx| view.selected_text(cx));
    assert_eq!(all.unwrap(), "One two\nthree\nTwo pages\nTwo pages");
}

#[gpui::test]
fn a_damaged_file_says_so_and_shows_once_it_is_whole(cx: &mut TestAppContext) {
    let (window, view) = open(&[("a.pdf", "nothing")], cx);
    assert!(window.shows("pdf-failure", cx));
    window.write_outside("a.pdf", &file(), cx);
    settle(&window, cx);
    let document = view.read_with(cx, |view, _| view.document().clone());
    let state = document.read_with(cx, |document, _| document.state().clone());
    assert!(matches!(state, State::Open(pages) if pages.len() == 4));
}

#[gpui::test]
fn a_note_shows_the_page_that_it_embeds(cx: &mut TestAppContext) {
    let made = Rc::new(RefCell::new(None));
    let slot = made.clone();
    let start = move |cx: &mut gpui::App| {
        init(cx);
        cx.observe_new::<PdfEmbeds>(move |_, _, cx| {
            slot.borrow_mut().replace(cx.entity());
        })
        .detach();
    };
    let note = format!(
        "Text\n\n![[a.pdf#page=2]]\n{}\n![[b.pdf]]\n",
        "\nmore\n".repeat(200)
    );
    let files = [("n.md", &*note), ("a.pdf", &file()), ("b.pdf", &file())];
    let window = TestWindow::new(&files, start, cx);
    window.open_note("n.md", cx);
    settle(&window, cx);
    assert!(window.shows("pdf-embed-page", cx));
    let embeds: Entity<PdfEmbeds> = made.borrow_mut().take().unwrap();
    let states = embeds.read_with(cx, |embeds, cx| {
        let documents = embeds.views().map(|view| view.read(cx).document().read(cx));
        documents
            .map(|document| document.state().clone())
            .collect::<Vec<_>>()
    });
    // The other one is far below, so no process reads it yet.
    assert!(matches!(&states[..], [State::Open(_), State::Opening]));
    window.click("pdf-embed-page", cx);
    settle(&window, cx);
    assert_eq!(page_of(&view(&window, cx), cx), 1);
}

#[gpui::test]
fn a_page_that_ends_the_reader_is_left_out_after_try_again(cx: &mut TestAppContext) {
    let start = |cx: &mut gpui::App| {
        init(cx);
        cx.set_global(PdfLaunch(Launch::Thread { dies_on: Some(1) }));
    };
    let window = TestWindow::new(&[("a.pdf", &file())], start, cx);
    window.open_note("a.pdf", cx);
    settle(&window, cx);
    let view = view(&window, cx);
    let document = view.read_with(cx, |view, _| view.document().clone());
    assert!(window.shows("pdf-failure", cx));
    assert!(!document.read_with(cx, |document, _| document.has_reader()));
    window.click("pdf-try-again", cx);
    settle(&window, cx);
    document.read_with(cx, |document, _| {
        assert!(matches!(document.state(), State::Open(_)));
        assert!(document.is_broken(1) && !document.is_broken(0));
        assert!(document.text(0).is_some());
    });
}

#[gpui::test]
fn a_password_opens_the_file_and_is_kept_nowhere(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("a.pdf"), LOCKED).unwrap();
    let window = TestWindow::open(folder, init, cx);
    window.open_note("a.pdf", cx);
    settle(&window, cx);
    let document = view(&window, cx).read_with(cx, |view, _| view.document().clone());
    let state =
        |cx: &TestAppContext| document.read_with(cx, |document, _| document.state().clone());
    assert_eq!(state(cx), State::NeedsPassword { is_wrong: false });
    window.typed("wrong", cx);
    window.keys("enter", cx);
    settle(&window, cx);
    assert_eq!(state(cx), State::NeedsPassword { is_wrong: true });
    window.typed("pitaya", cx);
    window.keys("enter", cx);
    settle(&window, cx);
    assert!(matches!(state(cx), State::Open(_)));

    cx.executor().advance_clock(Duration::from_secs(10));
    cx.run_until_parked();
    let session = window.update(cx, |workspace, _, cx| workspace.session(cx));
    let session = serde_json::to_string(&session).unwrap();
    assert!(
        session.contains("a.pdf") && !session.contains("pitaya\""),
        "{session}"
    );
    let mut folders = vec![
        window.folder.path().to_owned(),
        window.data.path().to_owned(),
    ];
    let mut has_session = false;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
                has_session |= text.contains("a.pdf");
                let text = text.replace(".pitaya", "");
                assert!(!text.contains("pitaya"), "{}", path.display());
            }
        }
    }
    assert!(has_session, "the app has saved its state");
}
