#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{cell::Cell, fs, rc::Rc};

use gpui::{Entity, TestAppContext};
use live_index::{LiveIndex, LiveIndexEvent};
use notes_index::Bookmarks;
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};

fn index(window: &TestWindow, cx: &mut TestAppContext) -> Entity<LiveIndex> {
    let vault = window.vault(cx);
    cx.update(|cx| LiveIndex::of(&vault, cx))
}

fn sources(index: &Entity<LiveIndex>, note: &str, cx: &TestAppContext) -> Vec<String> {
    index.read_with(cx, |index, _| {
        let links = index.snapshot().unwrap().backlinks(&vault_path(note));
        links.iter().map(|link| link.source.to_string()).collect()
    })
}

#[gpui::test]
fn text_counts_as_soon_as_it_is_saved(cx: &mut TestAppContext) {
    let notes = [("a.md", "[[b]]"), ("b.md", ""), ("c.md", "")];
    let window = TestWindow::new(&notes, live_index::init, cx);
    let index = index(&window, cx);
    assert_eq!(sources(&index, "b.md", cx), ["a.md"]);

    window.open_note("c.md", cx);
    window.typed("see [[b]]", cx);
    assert_eq!(sources(&index, "b.md", cx), ["a.md"]);
    window.save(cx);
    assert_eq!(sources(&index, "b.md", cx), ["a.md", "c.md"]);

    fs::remove_file(window.folder.path().join("a.md")).unwrap();
    window.write_outside("d.md", "[b](b.md)", cx);
    assert_eq!(sources(&index, "b.md", cx), ["c.md", "d.md"]);
}

#[gpui::test]
fn an_index_that_starts_late_misses_nothing(cx: &mut TestAppContext) {
    let window = TestWindow::new(&[("a.md", "")], |_| {}, cx);
    window.write_outside("b.md", "[[a]]", cx);
    let index = index(&window, cx);
    cx.run_until_parked();
    assert_eq!(sources(&index, "a.md", cx), ["b.md"]);
    assert_eq!(index, self::index(&window, cx));
}

#[gpui::test]
fn bookmarks_follow_renames_and_other_programs(cx: &mut TestAppContext) {
    let file = r#"{"version":1,"items":[{"path":"a/one.md","addedAt":1}]}"#;
    let notes = [("a/one.md", ""), (".pitaya/bookmarks.json", file)];
    let window = TestWindow::new(&notes, live_index::init, cx);
    let index = index(&window, cx);
    let bookmarks = |cx: &TestAppContext| -> Vec<String> {
        index.read_with(cx, |index, _| {
            let items = index.bookmarks().items().iter();
            items.map(|bookmark| bookmark.path.to_string()).collect()
        })
    };
    assert_eq!(bookmarks(cx), ["a/one.md"]);
    window.update(cx, |workspace, window, cx| {
        workspace
            .move_file(vault_path("a"), vault_path("b"), window, cx)
            .detach();
    });
    assert_eq!(bookmarks(cx), ["b/one.md"]);
    assert!(
        window
            .on_disk(".pitaya/bookmarks.json")
            .unwrap()
            .contains("b/one.md")
    );

    window.write_outside(".pitaya/bookmarks.json", r#"["two.md"]"#, cx);
    assert_eq!(bookmarks(cx), ["two.md"]);
    index
        .update(cx, |index, cx| {
            let add = |vault: &vault::Vault| {
                Bookmarks::set(vault, &vault_path("three.md"), true).map(drop)
            };
            index.change_bookmarks(add, cx)
        })
        .detach();
    cx.run_until_parked();
    assert_eq!(bookmarks(cx), ["two.md", "three.md"]);
}

#[gpui::test]
fn a_rename_that_the_last_run_left_is_finished_first(cx: &mut TestAppContext) {
    let journal = r#"{"version":1,"files":{"from":"Old.md","to":"New.md"},"notes":[]}"#;
    let notes = [("New.md", ""), (".pitaya/cache/rename.json", journal)];
    let resumed = Rc::new(Cell::new(false));
    let seen = resumed.clone();
    let init = move |cx: &mut gpui::App| {
        live_index::init(cx);
        cx.observe_new::<LiveIndex>(move |_, _, cx| {
            let seen = seen.clone();
            cx.subscribe(&cx.entity(), move |_, _, event, _| {
                let LiveIndexEvent::RenameResumed(report) = event;
                seen.set(report.failed.is_empty());
            })
            .detach();
        })
        .detach();
    };
    let window = TestWindow::new(&notes, init, cx);
    assert!(resumed.get());
    assert_eq!(window.on_disk(".pitaya/cache/rename.json"), None);
}
