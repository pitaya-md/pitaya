#![allow(
    clippy::unwrap_used,
    reason = "helpers outside #[test] functions unwrap too"
)]

use std::{fs, os::unix::fs::PermissionsExt, time::Duration};

use gpui::{App, AppContext, Entity, TestAppContext};
use pretty_assertions::assert_eq;
use test_window::{TestWindow, vault_path};
use workspace::{
    Commands, Document, FileMove, Shell,
    actions::{CloseTab, FocusSidebar},
};

fn init(cx: &mut App) {
    live_index::init(cx);
    link_rename::init(cx).unwrap();
}

fn rename(window: &TestWindow, from: &str, to: &str, cx: &mut TestAppContext) {
    window.update(cx, |workspace, window, cx| {
        workspace
            .move_file(vault_path(from), vault_path(to), window, cx)
            .detach();
    });
}

fn undo(window: &TestWindow, cx: &mut TestAppContext) {
    let action = cx.update(|cx| {
        let command = Commands::get("file.undo-rename", cx).unwrap();
        command.action().boxed_clone()
    });
    cx.update_window(window.shell.into(), |_, window, cx| {
        window.dispatch_action(action, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn text(document: &Entity<Document>, cx: &TestAppContext) -> String {
    document.read_with(cx, |document, cx| {
        document.buffer().read(cx).snapshot().to_string()
    })
}

fn question(cx: &TestAppContext) -> String {
    cx.pending_prompt().unwrap().0
}

#[gpui::test]
fn a_rename_keeps_what_an_open_canvas_has_not_saved(cx: &mut TestAppContext) {
    let canvas = r#"{"nodes":[{"id":"a","type":"file","file":"Plan.md","x":0}]}"#;
    let notes = [("Plan.md", "The plan\n"), ("Board.canvas", canvas)];
    let window = TestWindow::new(&notes, init, cx);
    let board = window.vault(cx).update(cx, |vault, cx| {
        vault.open_document(&vault_path("Board.canvas"), cx)
    });
    cx.run_until_parked();
    let board = cx.foreground_executor().block_test(board).unwrap();
    board.update(cx, |board, cx| {
        let place = canvas.find("0}").unwrap();
        board.buffer().clone().update(cx, |buffer, cx| {
            buffer.edit([(place..place + 1, "70")], cx).unwrap();
        });
    });

    cx.update(|cx| cx.reset_prompt_builder());
    rename(&window, "Plan.md", "Goals.md", cx);
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();
    let expected = canvas.replace("Plan.md", "Goals.md").replace('0', "70");
    assert_eq!(text(&board, cx), expected);
    assert_eq!(window.on_disk("Board.canvas").unwrap(), expected);
}

#[gpui::test]
fn a_rename_with_open_and_unsaved_notes_loses_nothing(cx: &mut TestAppContext) {
    let notes = [
        ("Plan.md", "The plan\n"),
        ("Home.md", "See [[Plan]].\n"),
        ("Log.md", "Empty\n"),
        ("Other.md", "[p](Plan.md)\n"),
    ];
    let window = TestWindow::new(&notes, init, cx);
    window.open_note("Home.md", cx);
    let home = window.document(cx);
    window.typed("typed in home, [[Plan]] ", cx);
    window.open_note("Log.md", cx);
    let log = window.document(cx);
    window.typed("typed in log, [[Plan]] ", cx);
    window.open_note("Plan.md", cx);
    let plan = window.document(cx);
    window.typed("typed in plan, ", cx);

    rename(&window, "Plan.md", "Goals.md", cx);
    assert_eq!(question(cx), "Update links in 3 notes?");
    assert_eq!(window.on_disk("Goals.md"), None);
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();

    let expected = [
        (
            &home,
            "Home.md",
            "typed in home, [[Goals]] See [[Goals]].\n",
        ),
        (&log, "Log.md", "typed in log, [[Goals]] Empty\n"),
        (&plan, "Goals.md", "typed in plan, The plan\n"),
    ];
    for (document, path, expected) in expected {
        assert_eq!(text(document, cx), expected);
        assert_eq!(window.on_disk(path).unwrap(), expected);
        assert!(document.read_with(cx, |document, _| document.problem().is_none()));
    }
    assert_eq!(window.on_disk("Other.md").unwrap(), "[p](Goals.md)\n");
    assert_eq!(window.on_disk("Plan.md"), None);

    window.typed("after, ", cx);
    window.click("toast.action", cx);
    assert_eq!(window.on_disk("Other.md").unwrap(), "[p](Plan.md)\n");
    assert_eq!(
        window.on_disk("Plan.md").unwrap(),
        "typed in plan, after, The plan\n"
    );
    assert_eq!(text(&home, cx), "typed in home, [[Plan]] See [[Plan]].\n");
    undo(&window, cx);
    assert_eq!(window.on_disk("Goals.md"), None);
}

#[gpui::test]
fn a_window_that_closes_in_the_middle_does_not_stop_later_renames(cx: &mut TestAppContext) {
    let notes = [("Plan.md", ""), ("Home.md", "[[Plan]]")];
    let closed = TestWindow::new(&notes, init, cx);
    rename(&closed, "Plan.md", "Goals.md", cx);
    assert!(cx.has_pending_prompt());
    cx.update_window(closed.shell.into(), |_, window, _| window.remove_window())
        .unwrap();
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();

    let folder = tempfile::tempdir().unwrap();
    test_window::write(folder.path(), "Trip.md", "");
    let root = folder.path().canonicalize().unwrap();
    let shell = cx.add_window(|window, cx| {
        let mut shell = Shell::new(window, cx);
        shell.open(root, window, cx);
        shell
    });
    cx.run_until_parked();
    let workspace = shell
        .read_with(cx, |shell, _| shell.workspace().unwrap().clone())
        .unwrap();
    cx.update_window(shell.into(), |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            let (from, to) = (vault_path("Trip.md"), vault_path("Oslo.md"));
            workspace.move_file(from, to, window, cx).detach();
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(folder.path().join("Oslo.md").exists());
}

#[gpui::test]
fn a_folder_moves_with_the_links_of_its_notes(cx: &mut TestAppContext) {
    let notes = [
        ("work/a.md", "[b](b.md) [out](../out.md)"),
        ("work/b.md", ""),
        ("out.md", "[a](work/a.md)"),
        ("old/x.md", ""),
    ];
    let window = TestWindow::new(&notes, init, cx);
    window.open_note("work/a.md", cx);
    window.typed("typed ", cx);
    rename(&window, "work", "old/work", cx);
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();
    assert_eq!(
        window.on_disk("old/work/a.md").unwrap(),
        "typed [b](b.md) [out](../../out.md)"
    );
    assert_eq!(window.on_disk("out.md").unwrap(), "[a](old/work/a.md)");
    assert_eq!(window.text(cx), "typed [b](b.md) [out](../../out.md)");
}

#[gpui::test]
fn files_that_move_together_ask_once_and_come_back(cx: &mut TestAppContext) {
    let notes = [
        ("a.md", "[b](b.md) [home](Home.md)"),
        ("b.md", "[a](a.md)"),
        ("Home.md", "[a](a.md) [b](b.md)"),
        ("old/x.md", ""),
    ];
    let window = TestWindow::new(&notes, init, cx);
    window.act(FocusSidebar, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    window.keys("a shift-down secondary-x o secondary-v", cx);
    assert_eq!(question(cx), "Update links in 2 notes?");
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    let moved = [
        ("old/a.md", "[b](b.md) [home](../Home.md)"),
        ("old/b.md", "[a](a.md)"),
        ("Home.md", "[a](old/a.md) [b](old/b.md)"),
    ];
    for (path, text) in moved {
        assert_eq!(window.on_disk(path).unwrap(), text);
    }
    window.keys("secondary-z", cx);
    assert!(!cx.has_pending_prompt());
    for (path, text) in notes {
        assert_eq!(window.on_disk(path).unwrap(), text);
    }
    assert_eq!(window.on_disk("old/a.md"), None);
}

#[gpui::test]
fn files_of_one_name_do_not_take_each_others_place(cx: &mut TestAppContext) {
    let notes = [("one/a.md", "1"), ("two/a.md", "2"), ("to/x.md", "")];
    let window = TestWindow::new(&notes, init, cx);
    window.update(cx, |workspace, window, cx| {
        let steps = ["one/a.md", "two/a.md"].map(|from| FileMove {
            from: vault_path(from),
            to: vault_path("to/a.md"),
        });
        workspace.move_files(steps.into(), window, cx).detach();
    });
    assert_eq!(window.on_disk("one/a.md").unwrap(), "1");
    assert_eq!(window.on_disk("two/a.md").unwrap(), "2");
    assert_eq!(window.on_disk("to/a.md"), None);
}

#[gpui::test]
fn a_note_that_cannot_be_written_is_reported(cx: &mut TestAppContext) {
    let notes = [
        ("Plan.md", ""),
        ("Home.md", "[[Plan]]"),
        ("Log.md", "[[Plan]]"),
    ];
    let window = TestWindow::new(&notes, init, cx);
    window.open_note("Plan.md", cx);
    let locked = window.folder.path().join("Log.md");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
    rename(&window, "Plan.md", "Goals.md", cx);
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();
    assert_eq!(window.on_disk("Home.md").unwrap(), "[[Goals]]");
    assert_eq!(window.on_disk("Log.md").unwrap(), "[[Plan]]");
    window.keys("down enter", cx);
    let shown = window.workspace(cx).read_with(cx, |workspace, cx| {
        workspace.pane().read(cx).active_path().unwrap().to_string()
    });
    assert_eq!(shown, "Log.md");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
}

#[gpui::test]
fn text_that_cannot_be_saved_stops_the_change_of_links(cx: &mut TestAppContext) {
    let notes = [("Plan.md", ""), ("Home.md", "[[Plan]]")];
    let window = TestWindow::new(&notes, init, cx);
    window.open_note("Home.md", cx);
    let locked = window.folder.path().join("Home.md");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o444)).unwrap();
    window.typed("typed ", cx);
    rename(&window, "Plan.md", "Goals.md", cx);
    assert_eq!(question(cx), "The links to “Plan” cannot be updated now");
    cx.simulate_prompt_answer("Rename Only");
    cx.run_until_parked();
    assert_eq!(window.on_disk("Goals.md").unwrap(), "");
    assert_eq!(window.text(cx), "typed [[Plan]]");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o644)).unwrap();
}

#[gpui::test]
fn a_taken_name_changes_nothing(cx: &mut TestAppContext) {
    let notes = [("a.md", "a"), ("b.md", "b"), ("c.md", "[[a]]")];
    let window = TestWindow::new(&notes, init, cx);
    rename(&window, "a.md", "b.md", cx);
    assert!(!cx.has_pending_prompt());
    assert_eq!(window.on_disk("a.md").unwrap(), "a");
    assert_eq!(window.on_disk("b.md").unwrap(), "b");
    assert_eq!(window.on_disk("c.md").unwrap(), "[[a]]");
}

/// Lets one task after the other run until something is true.
fn run_until(cx: &mut TestAppContext, is_true: impl Fn(&mut TestAppContext) -> bool) {
    while !is_true(cx) {
        if !cx.executor().tick() {
            cx.executor().advance_clock(Duration::from_millis(100));
        }
    }
}

/// Renames a note that `Home.md` links to. The user types in `Home.md` before the rename and as
/// soon as `moment` comes, and then every word is in the file.
fn type_during_a_rename(
    moment: impl Fn(&TestWindow, &mut TestAppContext) -> bool,
    cx: &mut TestAppContext,
) {
    let notes = [("Plan.md", ""), ("Home.md", "[[Plan]]\n")];
    let window = TestWindow::new(&notes, init, cx);
    window.open_note("Home.md", cx);
    let home = window.document(cx);
    let write = |word: &str, cx: &mut TestAppContext| {
        let buffer = home.read_with(cx, |home, _| home.buffer().clone());
        buffer.update(cx, |buffer, cx| {
            let end = buffer.snapshot().len();
            buffer.edit([(end..end, word)], cx).unwrap();
        });
    };

    write("before ", cx);
    let workspace = window.workspace(cx);
    cx.update_window(window.shell.into(), |_, window, cx| {
        workspace.update(cx, |workspace, cx| {
            workspace
                .move_file(vault_path("Plan.md"), vault_path("Goals.md"), window, cx)
                .detach();
        });
    })
    .unwrap();
    run_until(cx, |cx| cx.has_pending_prompt());
    if moment(&window, cx) {
        write("during ", cx);
        cx.simulate_prompt_answer("Update Links");
    } else {
        cx.simulate_prompt_answer("Update Links");
        run_until(cx, |cx| moment(&window, cx));
        write("during ", cx);
    }
    cx.run_until_parked();
    window.save(cx);

    assert_eq!(window.on_disk("Goals.md").unwrap(), "");
    let saved = window.on_disk("Home.md").unwrap();
    assert_eq!(saved, "[[Goals]]\nbefore during ");
    assert_eq!(text(&home, cx), saved);
}

#[gpui::test]
fn words_typed_while_the_question_is_open_survive(cx: &mut TestAppContext) {
    type_during_a_rename(|_, cx| cx.has_pending_prompt(), cx);
}

#[gpui::test]
fn words_typed_right_after_the_answer_survive(cx: &mut TestAppContext) {
    type_during_a_rename(|_, cx| !cx.has_pending_prompt(), cx);
}

#[gpui::test]
fn words_typed_when_the_file_has_moved_survive(cx: &mut TestAppContext) {
    type_during_a_rename(|window, _| window.on_disk("Goals.md").is_some(), cx);
}

#[gpui::test]
fn words_typed_when_the_links_are_written_survive(cx: &mut TestAppContext) {
    let has_new_link = |window: &TestWindow, _: &mut TestAppContext| {
        let home = window.on_disk("Home.md");
        home.is_some_and(|home| home.contains("[[Goals]]"))
    };
    type_during_a_rename(has_new_link, cx);
}

#[gpui::test]
fn a_folder_note_is_renamed_and_taken_back_with_its_folder(cx: &mut TestAppContext) {
    let notes = [("Books/Books.md", "all books"), ("Home.md", "[[Books]]")];
    let window = TestWindow::new(&notes, init, cx);
    window.open_note("Books/Books.md", cx);
    rename(&window, "Books", "Novels", cx);
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();
    assert_eq!(window.on_disk("Novels/Novels.md").unwrap(), "all books");
    assert_eq!(window.on_disk("Home.md").unwrap(), "[[Novels]]");
    window.typed("typed, ", cx);

    undo(&window, cx);
    let taken_back = window.on_disk("Books/Books.md").unwrap();
    assert_eq!(taken_back, "typed, all books");
    assert_eq!(window.on_disk("Home.md").unwrap(), "[[Books]]");

    rename(&window, "Books", "Shelf/Books", cx);
    assert!(window.on_disk("Shelf/Books/Books.md").is_some());
}

#[gpui::test]
fn the_tabs_of_a_rename_that_the_last_run_left_come_back(cx: &mut TestAppContext) {
    let session = r#"{
        "panes": {"root": {"id": "root", "activeTabId": "b", "tabs": [
            {"id": "a", "filePath": "Books/Dune.md"},
            {"id": "c", "filePath": "Novels/Dune.md"},
            {"id": "b", "filePath": "Books/Books.md", "position": {"anchor": 4, "head": 4}}
        ]}},
        "splitTree": {"type": "leaf", "id": "root"},
        "activePaneId": "root"
    }"#;
    let journal = r#"{
        "version": 1,
        "files": {"from": "Books", "to": "Novels"},
        "then": [{"from": "Novels/Books.md", "to": "Novels/Novels.md"}]
    }"#;
    let notes = [
        ("Novels/Dune.md", "sand"),
        ("Novels/Books.md", "all books"),
        (".pitaya/workspace.json", session),
        (".pitaya/cache/rename.json", journal),
    ];
    let window = TestWindow::new(&notes, init, cx);
    let tabs = window.workspace(cx).read_with(cx, |workspace, cx| {
        let paths = workspace.pane().read(cx).paths();
        paths.map(ToString::to_string).collect::<Vec<_>>()
    });
    assert_eq!(tabs, ["Novels/Dune.md", "Novels/Novels.md"]);
    window.typed("the ", cx);
    window.save(cx);
    assert_eq!(window.on_disk("Novels/Novels.md").unwrap(), "all the books");
}

#[gpui::test]
fn a_rename_from_the_title_goes_on_after_the_tab_closes(cx: &mut TestAppContext) {
    let notes = [("Plan.md", "The plan\n"), ("Home.md", "See [[Plan]].\n")];
    let window = TestWindow::new(&notes, init, cx);
    cx.update(|cx| cx.reset_prompt_builder());
    window.open_note("Plan.md", cx);
    window.click("note-title", cx);
    window.keys("end", cx);
    window.typed(" B", cx);
    window.keys("enter", cx);
    window.act(CloseTab, cx);
    assert_eq!(question(cx), "Update links in 1 note?");
    cx.simulate_prompt_answer("Update Links");
    cx.run_until_parked();

    assert_eq!(window.on_disk("Plan.md"), None);
    assert_eq!(window.on_disk("Plan B.md").unwrap(), "The plan\n");
    assert_eq!(window.on_disk("Home.md").unwrap(), "See [[Plan B]].\n");
}
