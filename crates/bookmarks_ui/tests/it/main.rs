#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use bookmarks_ui::BookmarksPanel;
use gpui::{App, TestAppContext};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use workspace::actions::ShowPanel;

const FILE: &str = ".pitaya/bookmarks.json";
const NOTES: &[(&str, &str)] = &[
    ("a.md", "A"),
    ("b.md", "B"),
    ("deep/c.md", "C"),
    ("other.md", ""),
    (
        FILE,
        r#"{"version": 1, "items": [{"path": "a.md"}, {"path": "b.md"}, {"path": "deep/c.md"}]}"#,
    ),
];

fn init(cx: &mut App) {
    live_index::init(cx);
    bookmarks_ui::init(cx).unwrap();
}

fn show(window: &TestWindow, cx: &mut TestAppContext) {
    window.act(ShowPanel(BookmarksPanel::ID.into()), cx);
}

fn bookmarks(window: &TestWindow, cx: &TestAppContext) -> Vec<String> {
    window.workspace(cx).read_with(cx, |workspace, cx| {
        let panel = workspace.panel::<BookmarksPanel>().unwrap().read(cx);
        let rows = panel.rows(cx).into_iter().map(|row| {
            let star = if row.is_active { "*" } else { "" };
            let lost = if row.is_missing { " (lost)" } else { "" };
            format!("{}{star}{lost}", row.note)
        });
        rows.collect()
    })
}

#[gpui::test]
fn bookmarks_follow_their_notes(cx: &mut TestAppContext) {
    let window = TestWindow::new(NOTES, init, cx);
    show(&window, cx);
    window.update(cx, |workspace, window, cx| {
        workspace
            .move_file(vault_path("deep"), vault_path("far"), window, cx)
            .detach();
    });
    assert_eq!(bookmarks(&window, cx), ["a.md", "b.md", "far/c.md"]);

    std::fs::remove_file(window.folder.path().join("a.md")).unwrap();
    window.rescan(cx);
    assert_eq!(bookmarks(&window, cx), ["a.md (lost)", "b.md", "far/c.md"]);
}
