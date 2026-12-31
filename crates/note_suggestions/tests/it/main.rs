#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use gpui::{App, Entity, TestAppContext};
use markdown_ui::NoteEditor;
use pretty_assertions::assert_eq;
use test_window::TestWindow;

fn open(files: &[(&str, &str)], cx: &mut TestAppContext) -> TestWindow {
    let init = |cx: &mut App| {
        live_index::init(cx);
        note_suggestions::init(cx).unwrap();
    };
    let window = TestWindow::new(files, init, cx);
    window.open_note("a.md", cx);
    window.keys("cmd-down", cx);
    window
}

/// Each row of the list with what is beside it.
fn list(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    let writing: Entity<NoteEditor> = window.workspace(cx).read_with(cx, |workspace, cx| {
        let note = workspace.pane().read(cx).active_note().unwrap();
        note.read(cx).writing().clone()
    });
    writing.read_with(cx, |writing, cx| {
        let open = writing.suggestions(cx).into_iter();
        let rows = open.flat_map(|open| &open.items);
        rows.map(|row| match &row.detail {
            Some(detail) => format!("{} ({detail})", row.label),
            None => row.label.to_string(),
        })
        .collect()
    })
}

#[gpui::test]
fn two_brackets_link_a_note_by_its_name_or_an_alias(cx: &mut TestAppContext) {
    let files = [
        ("a.md", ""),
        ("work/Plan.md", "---\naliases: [Roadmap]\n---\n"),
        ("Plants.md", ""),
    ];
    let window = open(&files, cx);
    window.typed("see [[pla", cx);
    assert_eq!(list(&window, cx), ["Plants", "Plan (work)"]);
    window.keys("down enter", cx);
    assert_eq!(window.text(cx), "see [[Plan]]");
    window.typed(" and [[road", cx);
    assert_eq!(list(&window, cx), ["Roadmap (work/Plan)"]);
    window.keys("tab", cx);
    assert_eq!(window.text(cx), "see [[Plan]] and [[Plan|Roadmap]]");
}

#[gpui::test]
fn a_link_to_a_block_gives_it_an_id(cx: &mut TestAppContext) {
    let files = [
        ("a.md", "first block\n\n"),
        ("b.md", "# Title\n\nfar block\n\nknown ^id\n"),
    ];
    let window = open(&files, cx);
    window.typed("[[^fir", cx);
    assert_eq!(list(&window, cx), ["first block"]);
    window.keys("enter", cx);
    let text = window.text(cx);
    let id = text.split(['^', '\n']).nth(1).unwrap();
    assert_eq!(text, format!("first block ^{id}\n\n[[#^{id}]]"));
    window.keys("secondary-z", cx);
    assert_eq!(window.text(cx), "first block\n\n[[^fir]]");

    window.keys("secondary-a backspace", cx);
    window.typed("[[b^", cx);
    assert_eq!(list(&window, cx), ["far block", "known ^id (^id)"]);
    window.keys("enter", cx);
    let text = window.text(cx);
    let id = text.trim_start_matches("[[b#^").trim_end_matches("]]");
    window.open_note("b.md", cx);
    let named = format!("# Title\n\nfar block ^{id}\n\nknown ^id\n");
    assert_eq!(window.text(cx), named);
}
